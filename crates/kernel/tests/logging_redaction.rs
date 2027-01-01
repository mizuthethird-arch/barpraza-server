//! No secret reaches a log line: the cases of logging-redaction.test.ts and new ones.

#[path = "logging/capture.rs"]
mod capture;

use std::error::Error;
use std::fmt;

use axum::body::Body;
use axum::extract::Request;
use axum::http::header::SET_COOKIE;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Router, middleware};
use kernel::error::{AppError, ErrorCode};
use kernel::logging::request_log;
use kernel::scrub::scrub;
use serde_json::{Value, json};
use tracing_subscriber::fmt::writer::MakeWriterExt;

use capture::{Output, log_of, log_to, send};

/// It holds no secret word: in a list, the item after such a word is hidden.
const TOKEN: &str = "leak-Zm9v_YmFy-1234";
const TABLE_ID: &str = "7d0c2a54-3f0e-4a43-9a51-0d5a2f4f6c11";
const REQUEST_ID: &str = "2b2c0f56-6f67-4d5b-9d3b-6b3b0a0f6b11";

const HIDDEN_HEADERS: [(&str, &str); 10] = [
    ("x-bp-identity", "leak-head.leak-claims.leak-sign"),
    ("x-csrf-token", "leak-csrf"),
    ("x-tracking-token", "leak-tracking"),
    ("x-pin-confirmation", "leak-pin"),
    ("x-api-key", "leak-api-key"),
    ("x-hub-signature-256", "sha256=leak-hub"),
    ("authorization", "Bearer leak-bearer"),
    ("cookie", "bp_session=leak-session; lang=gl"),
    ("x-forwarded-for", "203.0.113.7, 198.51.100.4"),
    ("x-real-ip", "198.51.100.23"),
];
const NEW_COOKIE: &str = "leak-set-cookie";
/// A part of every hidden value. No other text of the tests holds one of them.
const HIDDEN_VALUES: [&str; 14] = [
    "leak-head",
    "leak-claims",
    "leak-sign",
    "leak-csrf",
    "leak-tracking",
    "leak-pin",
    "leak-api-key",
    "leak-hub",
    "leak-bearer",
    "leak-session",
    "203.0.113.7",
    "198.51.100.4",
    "198.51.100.23",
    NEW_COOKIE,
];

// headers of a request > hides the secret headers on the line of a 200 and keeps what identifies the request
#[test]
fn headers_of_a_request_hides_the_secret_headers_on_the_line_of_a_200_and_keeps_what_identifies_the_request()
 {
    let output = log_of_request(with_hidden_headers("/api/v1/orders"));

    assert_hidden(&output, &HIDDEN_VALUES);
    let line = output.line("request completed");
    assert_request(&line, "/api/v1/orders");
    assert_eq!(line["res"]["statusCode"], 200);
    // The names stay, so the line shows what the caller sent.
    for (name, _) in HIDDEN_HEADERS {
        assert_eq!(line["req"]["headers"][name], "[REDACTED]", "header {name}");
    }
    assert_eq!(line["req"]["headers"]["x-request-id"], REQUEST_ID);
    assert_eq!(line["res"]["headers"]["set-cookie"], "[REDACTED]");
}

// headers of a request > hides the secret headers on the lines of a 500 and keeps the error
// Adapted: the line of an AppError has its text in `cause`, and an error of Rust has no stack.
#[test]
fn headers_of_a_request_hides_the_secret_headers_on_the_lines_of_a_500_and_keeps_the_error() {
    let output = log_of_request(with_hidden_headers("/api/v1/broken"));

    assert_hidden(&output, &HIDDEN_VALUES);
    let line = output.line("unhandled request error");
    assert_request(&line, "/api/v1/broken");
    let cause = line["cause"].as_str().expect("the line has the cause");
    assert!(cause.contains("stock did not answer"), "{cause}");
    assert_eq!(line["level"], 50);
    let errored = output.line("request errored");
    assert_request(&errored, "/api/v1/broken");
    assert_eq!(errored["res"]["statusCode"], 500);
    assert_eq!(errored["level"], 30);
}

// headers of a request > hides a secret URL in the referer
#[test]
fn headers_of_a_request_hides_a_secret_url_in_the_referer() {
    let mut request = get_request("/api/v1/orders");
    set_header(
        &mut request,
        "referer",
        &format!("https://bar.example/qr/{TOKEN}"),
    );

    let output = log_of_request(request);

    assert_hidden(&output, &[TOKEN]);
    let line = output.line("request completed");
    assert_eq!(
        line["req"]["headers"]["referer"],
        "https://bar.example/qr/[REDACTED]"
    );
}

// secrets in the path > hides the token of %s<token>%s and keeps the rest
#[test]
fn secrets_in_the_path_hides_the_token_of_token_and_keeps_the_rest() {
    let rows = [
        ("/api/v1/qr/", ""),
        ("/api/v1/qr/", "/orders"),
        ("/internal/qr/", ""),
        ("/internal/qr/", "?lang=gl"),
        ("/share/", ""),
        ("/share-links/", "/open"),
        ("/data-exports/", ""),
        ("/api/v1/data-exports/", "/file"),
    ];
    for (before, after) in rows {
        let output = log_of_request(get_request(&format!("{before}{TOKEN}{after}")));

        assert_hidden(&output, &[TOKEN]);
        let line = output.line("request completed");
        assert_eq!(line["req"]["url"], format!("{before}[REDACTED]{after}"));
    }
}

// secrets in the path > keeps %s whole
#[test]
fn secrets_in_the_path_keeps_whole() {
    let rows = [
        format!("/api/v1/tables/{TABLE_ID}/qr"),
        format!("/api/v1/tables/{TABLE_ID}/qr?format=svg"),
    ];
    for path in rows {
        let output = log_of_request(get_request(&path));

        assert_eq!(output.line("request completed")["req"]["url"], path);
    }
}

// secrets in the query > hides %s in the URL and in the parsed query
#[test]
fn secrets_in_the_query_hides_in_the_url_and_in_the_parsed_query() {
    for name in ["token", "code", "csrf", "signature"] {
        let path = format!("/api/v1/orders?lang=gl&{name}={TOKEN}&postcode=15001");
        let output = log_of_request(get_request(&path));

        assert_hidden(&output, &[TOKEN]);
        let line = output.line("request completed");
        assert_eq!(
            line["req"]["url"],
            format!("/api/v1/orders?lang=gl&{name}=[REDACTED]&postcode=15001")
        );
        assert_eq!(
            line["req"]["query"],
            json!({ "lang": "gl", name: "[REDACTED]", "postcode": "15001" }),
            "name {name}"
        );
    }
}

// a comma or a semicolon does not end the value of a query
#[test]
fn a_secret_query_value_with_a_comma_or_a_semicolon_is_hidden_whole() {
    for name in ["csrf", "signature", "code", "token"] {
        for sign in [',', ';'] {
            let path = format!("/api/v1/orders?{name}=leak-a{sign}leak-b&page=2");
            let hidden = format!("/api/v1/orders?{name}=[REDACTED]&page=2");
            let output = log_of_request(get_request(&path));

            let req = &output.line("request completed")["req"];
            assert_eq!(req["url"], hidden);
            assert_eq!(req["query"], json!({ name: "[REDACTED]", "page": "2" }));
            assert_eq!(scrub(&path), hidden);
        }
    }
}

// errors > hides a secret URL in the message and in the stack, and keeps the rest
// Adapted: an error of Rust has no stack. Its debug text takes that place.
#[test]
fn errors_hides_a_secret_url_in_the_message_and_in_the_stack_and_keeps_the_rest() {
    let error = leaking();
    let output = log_of(|| {
        tracing::error!(err = as_error(&error), debug = ?error, "unhandled request error");
    });

    assert_hidden(&output, &[TOKEN]);
    let line = output.line("unhandled request error");
    let message = "GET http://booking:3000/internal/qr/[REDACTED] failed";
    assert_eq!(line["err"]["message"], message);
    assert!(output.text().matches(message).count() >= 2, "{line}");
}

// errors > hides a secret query value in the message and keeps the words after it
#[test]
fn errors_hides_a_secret_query_value_in_the_message_and_keeps_the_words_after_it() {
    let text = format!("GET http://booking:3000/orders?token={TOKEN}&page=2 failed");
    let output = log_of_error(&LogError::new(&text));

    assert_hidden(&output, &[TOKEN]);
    assert_eq!(
        output.line("unhandled request error")["err"]["message"],
        "GET http://booking:3000/orders?token=[REDACTED]&page=2 failed"
    );
}

// errors > hides a bearer token in the message
#[test]
fn errors_hides_a_bearer_token_in_the_message() {
    let text = format!("payments refused Bearer {TOKEN} with 401");
    let output = log_of_error(&LogError::new(&text));

    assert_hidden(&output, &[TOKEN]);
    assert_eq!(
        output.line("unhandled request error")["err"]["message"],
        "payments refused Bearer [REDACTED] with 401"
    );
}

// errors > hides the secrets of a cause
#[test]
fn errors_hides_the_secrets_of_a_cause() {
    let output = log_of_error(&LogError::new("booking did not answer").caused_by(leaking()));

    assert_hidden(&output, &[TOKEN]);
    let line = output.line("unhandled request error");
    let message = line["err"]["message"].as_str().expect("a message");
    assert!(message.contains("booking did not answer"), "{message}");
    assert_eq!(
        line["err"]["causes"],
        json!(["GET http://booking:3000/internal/qr/[REDACTED] failed"])
    );
}

// errors > hides the secrets of every error of an AggregateError
// Adapted: an error with a list of causes. The headers of one stand beside it.
#[test]
fn errors_hides_the_secrets_of_every_error_of_an_aggregateerror() {
    let second = LogError::new(&format!("second Bearer {TOKEN}"));
    let error = LogError::new("both calls failed").caused_by(leaking().caused_by(second));
    let output = log_of(|| {
        let details = json!({ "headers": { "X-Api-Key": TOKEN } });
        tracing::error!(err = as_error(&error), %details, "unhandled request error");
    });

    assert_hidden(&output, &[TOKEN]);
    let line = output.line("unhandled request error");
    let message = line["err"]["message"].as_str().expect("a message");
    assert!(message.contains("both calls failed"), "{message}");
    assert_eq!(
        line["err"]["causes"],
        json!([
            "GET http://booking:3000/internal/qr/[REDACTED] failed",
            "second Bearer [REDACTED]"
        ])
    );
}

// errors > hides the headers an error carries in %s
// Adapted: the fields stand beside the error, because an error of Rust carries none.
#[test]
fn errors_hides_the_headers_an_error_carries_in() {
    let deep = json!({ "X-Tracking-Token": TOKEN, "Accept": "text/csv" });
    let rows = [
        (
            "config",
            json!({ "config": { "headers": { "X-BP-Identity": TOKEN, "Accept": "text/csv" } } }),
        ),
        (
            "request",
            json!({ "request": { "headers": { "X-CSRF-Token": TOKEN, "Accept": "text/csv" } } }),
        ),
        (
            "response",
            json!({ "response": { "headers": { "Set-Cookie": [format!("sid={TOKEN}")], "Accept": "text/csv" } } }),
        ),
        (
            "deep",
            json!({ "calls": [{ "options": { "http": { "headers": deep } } }] }),
        ),
    ];
    for (place, details) in rows {
        let error = LogError::new("call failed");
        let output = log_of(|| {
            tracing::error!(err = as_error(&error), %details, "unhandled request error");
        });

        assert!(!output.text().contains(TOKEN), "{place}: {}", output.text());
        assert!(output.text().contains("text/csv"), "place {place}");
    }
}

// any other line > hides the value after a secret name in a flat list of headers
#[test]
fn any_other_line_hides_the_value_after_a_secret_name_in_a_flat_list_of_headers() {
    let output = log_of(|| {
        let list = json!([
            "X-CSRF-Token",
            TOKEN,
            "Accept",
            "*/*",
            "x-bp-identity",
            TOKEN
        ]);
        let upstream = json!({ "rawHeaders": list });
        tracing::info!(%upstream, "call");
    });

    let expected = json!([
        "X-CSRF-Token",
        "[REDACTED]",
        "Accept",
        "*/*",
        "x-bp-identity",
        "[REDACTED]"
    ]);
    assert_eq!(
        output.line("call")["upstream"],
        json!({ "rawHeaders": expected })
    );
}

// any other line > hides a secret URL in the message of the line
#[test]
fn any_other_line_hides_a_secret_url_in_the_message_of_the_line() {
    let output = log_of(|| tracing::info!("calling /internal/qr/{TOKEN} again"));

    output.line("calling /internal/qr/[REDACTED] again");
}

// any other line > hides the secrets bound to a child logger and keeps its other fields
#[test]
fn any_other_line_hides_the_secrets_bound_to_a_child_logger_and_keeps_its_other_fields() {
    let output = log_of(|| {
        let headers = json!({ "X-BP-Identity": TOKEN });
        let call = json!({ "url": format!("/api/v1/qr/{TOKEN}/orders") });
        tracing::info_span!("child", orderId = "o-1", %headers, %call)
            .in_scope(|| tracing::info!("from the child"));
    });

    assert_hidden(&output, &[TOKEN]);
    let line = output.line("from the child");
    assert_eq!(line["orderId"], "o-1");
    assert_eq!(
        line["call"],
        json!({ "url": "/api/v1/qr/[REDACTED]/orders" })
    );
}

// any other line > keeps ordinary fields as they are
// Adapted: tracing has no field with null, so the null is inside an object.
#[test]
fn any_other_line_keeps_ordinary_fields_as_they_are() {
    let tags = json!(["terrace", "lunch"]);
    let lines = json!([{ "name": "Pulpo á feira", "qty": 2, "table": null }]);
    let output = log_of(|| {
        tracing::info!(
            orderId = "o-1",
            statusCode = 201,
            count = 0,
            paid = false,
            shipping = "pickup",
            %tags,
            %lines,
            "order saved"
        );
    });

    let line = output.line("order saved");
    assert_eq!(line["orderId"], "o-1");
    assert_eq!(line["statusCode"], 201);
    assert_eq!(line["count"], 0);
    assert_eq!(line["paid"], false);
    assert_eq!(line["shipping"], "pickup");
    assert_eq!(line["tags"], tags);
    assert_eq!(line["lines"], lines);
    assert_eq!(line["level"], 30);
}

// lines sent to OpenTelemetry > carry no secret of a request that fails
// Adapted: it checks that every writer gets the scrubbed line. The case with a real exporter
// comes with T004.
#[test]
fn every_writer_gets_the_scrubbed_line_of_a_request_that_fails() {
    let (first, second) = (Output::default(), Output::default());
    let request = with_hidden_headers(&format!("/api/v1/broken?token={TOKEN}"));

    let outputs = first.clone().and(second.clone());
    log_to("info", outputs, || send(service(), request));

    second.line("unhandled request error");
    assert_hidden(&second, &HIDDEN_VALUES);
    assert_hidden(&second, &[TOKEN]);
    assert_eq!(second.text(), first.text());
}

// the part after /rota/calendar/ in url, referer and message
#[test]
fn calendar_link_is_hidden() {
    let path = format!("/api/v1/rota/calendar/{TOKEN}");
    let mut request = get_request(&path);
    set_header(
        &mut request,
        "referer",
        &format!("https://bar.example{path}"),
    );
    let output = log_of(|| {
        send(service(), request);
        tracing::info!("feed {path} read");
    });

    assert_hidden(&output, &[TOKEN]);
    let req = &output.line("request completed")["req"];
    let hidden = "/api/v1/rota/calendar/[REDACTED]";
    assert_eq!(req["url"], hidden);
    let referer = format!("https://bar.example{hidden}");
    assert_eq!(req["headers"]["referer"], referer);
    output.line(&format!("feed {hidden} read"));
}

// a secret in header, link and body of a request that fails
#[test]
fn a_failed_request_leaves_no_secret_of_header_link_and_body() {
    let mut request = Request::post(format!("/api/v1/qr/{TOKEN}/pay?code=leak-code"))
        .header("content-type", "application/json")
        .body(Body::from(r#"{"note":"leak-body","password":"leak-word"}"#))
        .expect("the request is valid");
    set_header(&mut request, "x-csrf-token", "leak-csrf");

    let output = log_of_request(request);

    let secrets = [TOKEN, "leak-code", "leak-body", "leak-word", "leak-csrf"];
    assert_hidden(&output, &secrets);
    assert_eq!(
        output.line("unhandled request error")["req"]["method"],
        "POST"
    );
    assert_eq!(
        output.line("request errored")["req"]["url"],
        "/api/v1/qr/[REDACTED]/pay?code=[REDACTED]"
    );
}

// every form of a secret in a text; X is the secret
#[test]
fn scrub_hides_every_form_of_a_secret() {
    let rows = [
        "/qr/X",
        "/share/X",
        "/share-links/X",
        "/data-exports/X",
        "/rota/calendar/X",
        // the end of a token in a path
        "/qr/X#top",
        "see '/qr/X' or \"/share/X\"",
        "/qr/X\n/share/X\tend",
        // query names, in any case
        "?token=X",
        "?code=X",
        "?csrf=X",
        "?signature=X",
        "/a?TOKEN=X&Code=X&b=1",
        "/a?access_token=X&refresh-token=X&idToken=X",
        "?token=X#top",
        "'?token=X' \"?code=X\" ?csrf=X end",
        // the word after Bearer, in any case
        "Bearer X",
        "bearer X, BEARER X; end",
        "\"Bearer X\"",
        // several at once, between letters of more than one byte
        "á /qr/X?token=X é Bearer X ñ",
    ];
    for row in rows {
        let text = row.replace('X', TOKEN);
        assert_eq!(scrub(&text), row.replace('X', "[REDACTED]"), "row {row}");
    }
}

// signs that belong to the secret
#[test]
fn scrub_takes_the_whole_secret() {
    let rows = [
        ("/qr/a.b=c%2Fd&e/f", "/qr/[REDACTED]/f"),
        ("?code=a/b?c=d&e=f", "?code=[REDACTED]&e=f"),
        ("Bearer a.b~c+d/e-f_g== x", "Bearer [REDACTED] x"),
    ];
    for (text, expected) in rows {
        assert_eq!(scrub(text), expected);
    }
}

// text that only looks like a secret
#[test]
fn scrub_keeps_all_other_text() {
    let rows = [
        "",
        "Pulpo á feira, 2 €",
        "/qr",
        "/qr/",
        "/qr/?lang=gl",
        "/qrs/abc/share",
        "/my-share/abc",
        "/shared/abc",
        "/calendar/abc",
        "/rota/abc",
        "/orders?postcode=15001&barcode=8410",
        "/orders?tokens=3&codes=4&signatures=5",
        "/orders?token=&page=2",
        "code=4 code: 5",
        "the token expired, wrong password",
        "a bearer: the card",
        "Bearer",
        "Bearer ",
    ];
    for text in rows {
        assert_eq!(scrub(text), text);
    }
}

// the keys of F-EDG-SECRETWORDS, in an object of a line
#[test]
fn every_secret_key_is_hidden_in_a_line() {
    let hidden = [
        "password",
        "pin",
        "token",
        "code",
        "cookie",
        "authorization",
        "csrf",
        "identity",
        "signature",
        "secret",
        "refreshToken",
        "Pin_Confirmation",
        "session-cookie",
        "user.password",
        "payment.card.token",
        "password2",
        "PINCode",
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
        "card number",
        "bp_session",
        "CODE",
        "x-api-key",
        "X-Forwarded-For",
        "X-Real-IP",
        "x_real_ip",
    ];
    for key in hidden {
        assert_eq!(
            logged(json!({ key: TOKEN })),
            json!({ key: "[REDACTED]" }),
            "key {key}"
        );
    }
}

// `code` is secret only as a whole name here: a line keeps statusCode
#[test]
fn ordinary_keys_stay_in_a_line() {
    let details = json!({
        "pinned": "a",
        "shipping": "b",
        "tokens": 3,
        "statusCode": 200,
        "error_code": "not_found",
        "error.code": "not_found",
        "user.name": "Ana",
        "card": "visa",
        "session": "s1",
        "postcode": "15001",
        "x-forwarded-proto": "https",
        "x-real-ip-count": 2,
    });

    assert_eq!(logged(details.clone()), details);
}

// fields of tracing often have a dot in their name
#[test]
fn a_field_with_a_dot_is_split_into_its_words() {
    let output = log_of(|| {
        tracing::info!(
            user.password = TOKEN,
            payment.card.token = TOKEN,
            user.name = "Ana",
            "test"
        );
    });

    assert_hidden(&output, &[TOKEN]);
    let line = output.line("test");
    assert_eq!(line["user.password"], "[REDACTED]");
    assert_eq!(line["payment.card.token"], "[REDACTED]");
    assert_eq!(line["user.name"], "Ana");
}

// the cause of an AppError can quote a link or the value of a row
#[test]
fn the_cause_of_an_app_error_is_scrubbed() {
    let rows = [
        format!("GET http://booking:3000/internal/qr/{TOKEN} failed"),
        format!("GET http://booking:3000/orders?token={TOKEN}&page=2 failed"),
        format!("payments refused Bearer {TOKEN} with 401"),
        format!("Duplicate entry 'https://bar.example/share/{TOKEN}' for key 'links.url'"),
    ];
    for text in rows {
        let error = LogError::new("query failed").caused_by(LogError::new(&text));
        let output = log_of(|| {
            let _answer = AppError::internal(Box::new(error)).into_response();
        });

        assert_hidden(&output, &[TOKEN]);
        let line = output.line("unhandled request error");
        let cause = line["cause"].as_str().expect("the line has the cause");
        let expected = text.replace(TOKEN, "[REDACTED]");
        assert!(cause.contains(&expected), "{cause}");
    }
}

// JSON escapes the text already, so the cause has no quotes of its own
#[test]
fn the_cause_of_an_app_error_is_plain_text() {
    for cause in ["stock did not answer", "stock said \"no\""] {
        let output = log_of(|| {
            let _answer = AppError::internal(cause.into()).into_response();
        });

        assert_eq!(output.line("unhandled request error")["cause"], cause);
    }
}

// the debug text of these two holds personal data under names that no list knows
#[test]
fn a_line_never_holds_the_debug_text_of_an_event_or_an_app_error() {
    let event = EventEnvelope {
        event_type: "order.created",
        data: json!({ "customer_name": "leak-name" }),
    };
    let error = AppError::internal("leak-cause".into());
    let refused: Result<(), _> = Err(AppError::new(ErrorCode::NotFound, "leak-message"));
    let output = log_of(|| {
        tracing::info!(?event, ?error, orderId = "o-1", "fields");
        tracing::info!(nested = ?Some(&event), pretty = %format!("{event:#?}"), "nested");
        tracing::info!("read {event:?}");
        tracing::info!("answered {refused:?}");
    });

    assert_eq!(output.lines().len(), 4, "every line is written");
    let secrets = ["leak-name", "customer_name", "leak-cause", "leak-message"];
    assert_hidden(&output, &secrets);
    assert_eq!(output.line("fields")["orderId"], "o-1");
}

// numbers, lists and objects are secrets too; null tells that there was none
#[test]
fn a_secret_of_any_type_is_replaced_whole_in_a_line() {
    let details = json!({ "pin": 1234, "token": ["a"], "cookie": { "a": "b" }, "secret": null });

    assert_eq!(
        logged(details),
        json!({ "pin": "[REDACTED]", "token": "[REDACTED]", "cookie": "[REDACTED]", "secret": null })
    );
}

// a one-time code can be a number
#[test]
fn a_number_under_code_is_hidden_in_a_line() {
    let output = log_of(|| {
        let details = json!({ "code": 987_654 });
        tracing::info!(code = 987_654, %details, "test");
    });

    let line = output.line("test");
    assert_eq!(line["code"], "[REDACTED]");
    assert_eq!(line["details"], json!({ "code": "[REDACTED]" }));
}

/// Has the same debug text as the event of the contracts, which the kernel does not know.
#[derive(Debug)]
#[expect(dead_code, reason = "only the debug text reads the fields")]
struct EventEnvelope {
    event_type: &'static str,
    data: Value,
}

/// An error with a text and maybe a cause.
#[derive(Debug)]
struct LogError {
    text: String,
    cause: Option<Box<LogError>>,
}

impl LogError {
    fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            cause: None,
        }
    }

    fn caused_by(self, cause: Self) -> Self {
        Self {
            cause: Some(Box::new(cause)),
            ..self
        }
    }
}

impl fmt::Display for LogError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.text)
    }
}

impl Error for LogError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        let cause = self.cause.as_deref()?;
        Some(cause)
    }
}

fn leaking() -> LogError {
    LogError::new(&format!(
        "GET http://booking:3000/internal/qr/{TOKEN} failed"
    ))
}

/// The error as a field of a line.
fn as_error(error: &LogError) -> &(dyn Error + 'static) {
    error
}

fn log_of_error(error: &LogError) -> Output {
    log_of(|| tracing::error!(err = as_error(error), "unhandled request error"))
}

/// The field `details` of a line, as the log has it.
fn logged(details: Value) -> Value {
    let output = log_of(|| tracing::info!(%details, "test"));
    output.line("test")["details"].clone()
}

fn service() -> Router {
    let cookie = [(SET_COOKIE, format!("bp_session={NEW_COOKIE}"))];
    let orders = (cookie.clone(), "ok");
    Router::new()
        .route("/api/v1/orders", get(|| async { orders }))
        .route("/api/v1/broken", get(|| async { (cookie, broken()) }))
        .route("/api/v1/qr/{token}/orders", get(|| async { "ok" }))
        .route(
            "/api/v1/qr/{token}/pay",
            post(|_: String| async { broken() }),
        )
        .layer(middleware::from_fn(request_log))
}

fn broken() -> impl IntoResponse {
    AppError::internal("stock did not answer".into())
}

fn get_request(path: &str) -> Request {
    Request::get(path)
        .body(Body::empty())
        .expect("the request is valid")
}

fn set_header(request: &mut Request, name: &'static str, value: &str) {
    let value = value.parse().expect("the value is a header value");
    request.headers_mut().insert(name, value);
}

fn with_hidden_headers(path: &str) -> Request {
    let mut request = get_request(path);
    for (name, value) in HIDDEN_HEADERS {
        set_header(&mut request, name, value);
    }
    set_header(&mut request, "x-request-id", REQUEST_ID);
    request
}

fn log_of_request(request: Request) -> Output {
    log_of(|| {
        send(service(), request);
    })
}

/// Checks what identifies a request.
fn assert_request(line: &Value, url: &str) {
    assert_eq!(line["req"]["id"], REQUEST_ID);
    assert_eq!(line["req"]["method"], "GET");
    assert_eq!(line["req"]["url"], url);
}

fn assert_hidden(output: &Output, secrets: &[&str]) {
    let text = output.text();
    assert!(!text.is_empty(), "there is no line");
    for secret in secrets {
        assert!(!text.contains(secret), "{secret} is in {text}");
    }
}
