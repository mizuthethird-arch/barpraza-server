//! The guards of the routes, through a whole service. The cases are those of `guards.test.ts`.

#[path = "auth_tools/app.rs"]
mod app;
#[allow(dead_code)] // Each test program uses only a part of these.
mod auth_tools;
#[allow(dead_code)]
mod http_tools;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use app::{Ended, Runs, auth, fault, get_with_cookie, request, service};
use auth_tools::{
    Mode, PANIC_TEXT, Source, TestKey, assert_no_faults, from_now, staff_claims, staff_with,
};
use axum::{Extension, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use http_tools::{Answer, run, send};
use kernel::auth::SessionDenylist;
use serde_json::{Value, json};

const REQUEST_ID: &str = "3f0c8a3e-6a0b-4a52-9d57-0b5d2f6f9c11";

/// A running service with one key, and what it was asked.
struct Stage {
    key: TestKey,
    ended: Arc<Ended>,
    runs: Runs,
    app: Router,
}

impl Stage {
    fn new() -> Self {
        Self::in_env("development")
    }

    fn in_env(env: &str) -> Self {
        let key = TestKey::new("key-1");
        let ended = Arc::new(Ended::default());
        let runs = Runs::default();
        let auth = auth(&Source::new(&[&key]), ended.clone(), env);
        let app = service(Some(auth), runs.routes());
        Self {
            key,
            ended,
            runs,
            app,
        }
    }

    fn token(&self, changes: Value) -> String {
        self.key.token(&staff_with(changes))
    }

    /// A GET with this token in the staff cookie, or in the customer cookie for `/me`.
    async fn get(&self, path: &str, token: &str) -> Answer {
        let cookie = if path == "/me" { "bp_c_at" } else { "bp_s_at" };
        get_with_cookie(&self.app, path, &format!("{cookie}={token}")).await
    }

    /// The faults of a table: the name of the row, the claims that differ and the status. The
    /// route runs only for 200.
    async fn faults(&self, path: &str, rows: &[(&str, Value, u16)]) -> Vec<String> {
        let mut faults = Vec::new();
        for (name, changes, status) in rows {
            let runs = self.runs.count();
            let answer = self.get(path, &self.token(changes.clone())).await;
            faults.extend(fault(name, &answer, *status));
            let has_run = self.runs.count() > runs;
            if has_run != (*status == 200) {
                faults.push(format!("{name}: the route ran: {has_run}"));
            }
        }
        faults
    }
}

/// The claims of a customer, as changes of those of a staff member.
fn customer() -> Value {
    json!({ "aud": "customer", "venue_id": null, "role": null, "permissions": null })
}

fn customer_with(changes: &Value) -> Value {
    let mut claims = customer();
    for (name, value) in changes.as_object().expect("an object") {
        claims[name] = value.clone();
    }
    claims
}

#[test]
fn t035_requirestaff_without_a_permission_key_lets_any_signed_in_staff_through_whatever_its_permissions()
 {
    run("silent", async {
        let stage = Stage::new();
        let rows = [
            ("no permission", json!({ "permissions": [] }), 200),
            ("another one", json!({ "permissions": ["stock.view"] }), 200),
        ];
        assert_no_faults(&stage.faults("/any-staff", &rows).await);

        let answer = stage.get("/any-staff", &stage.token(json!({}))).await;
        assert_eq!(answer.json()["venue_id"], "venue-1");
    });
}

#[test]
fn t035_requirestaff_without_a_permission_key_still_answers_401_session_expired_to_a_customer_token_and_to_no()
 {
    run("silent", async {
        let stage = Stage::new();
        let no_list = json!({ "permissions": "orders.view" });
        let rows = [
            ("a customer token", customer(), 401),
            ("no venue", json!({ "venue_id": null }), 401),
            ("permissions that are no list", no_list, 401),
        ];
        let mut faults = stage.faults("/any-staff", &rows).await;
        let none = send(&stage.app, request("/any-staff", &[])).await;
        faults.extend(fault("no cookie", &none, 401));
        assert_no_faults(&faults);
        assert_eq!(stage.runs.count(), 0);
    });
}

#[test]
fn t015_01_requirestaff_lets_a_valid_staff_token_with_the_permission_through_and_exposes_the_identity()
 {
    run("silent", async {
        let stage = Stage::new();
        let end = from_now(300);
        let token = stage.token(json!({ "exp": end }));
        let answer = stage.get("/orders", &token).await;
        let mut expected = json!({
            "kind": "staff",
            "id": "user-1",
            "venue_id": "venue-1",
            "role": "waiter",
            "permissions": ["orders.view"],
            "session_id": "session-1",
            "device_id": null,
            "staff_id": null,
            "name": null,
            "expires_at": end,
        });
        assert_eq!(answer.status, 200, "{}", answer.text);
        assert_eq!(without_request_id(&answer), expected);

        let more = json!({ "sid": "s1", "dev": "d1", "stf": "m1", "name": "Ana 😀", "exp": end });
        let answer = stage.get("/orders", &stage.token(more)).await;
        expected["session_id"] = json!("s1");
        expected["device_id"] = json!("d1");
        expected["staff_id"] = json!("m1");
        expected["name"] = json!("Ana 😀");
        assert_eq!(without_request_id(&answer), expected);

        // An empty text is no value.
        let empty = json!({ "sid": "s1", "dev": "", "stf": "", "name": "", "exp": end });
        let answer = stage.get("/orders", &stage.token(empty)).await;
        for name in ["device_id", "staff_id", "name"] {
            expected[name] = Value::Null;
        }
        assert_eq!(without_request_id(&answer), expected);
    });
}

#[test]
fn t015_01_requirestaff_finds_the_staff_cookie_among_other_cookies() {
    run("silent", async {
        let mut faults = Vec::new();
        for (env, right, wrong) in [
            ("development", "bp_s_at", "__Host-bp_s_at"),
            ("test", "bp_s_at", "__Host-bp_s_at"),
            ("production", "__Host-bp_s_at", "bp_s_at"),
        ] {
            let stage = Stage::in_env(env);
            let token = stage.token(json!({}));
            let rows = [
                (vec![format!("a=1; {right}={token}; b=2")], 200),
                (vec![format!("  {right}={token}  ")], 200),
                (vec![format!("a=1;{right}={token};b")], 200),
                (vec![format!("a=ü; {right}={token}")], 200),
                (vec!["a=1".to_string(), format!("{right}={token}")], 200),
                // The first one of a name counts.
                (vec![format!("{right}={token}; {right}=x")], 200),
                (vec![format!("{right}=x; {right}={token}")], 401),
                (vec![format!("{right}=; {right}={token}")], 401),
                (vec![format!("{right}=x"), format!("{right}={token}")], 401),
                // Not the staff cookie, or without a token.
                (vec![format!("{wrong}={token}")], 401),
                (vec![format!("x{right}={token}")], 401),
                (vec![format!("{}={token}", right.to_uppercase())], 401),
                (vec![format!("{right} ={token}")], 401),
                (vec![format!("a={right}={token}")], 401),
                (vec![format!("{right}=\"{token}\"")], 401),
                (vec![format!("{right}=")], 401),
                (vec![right.to_string()], 401),
                (vec![String::new()], 401),
                (vec![";=;==;".to_string()], 401),
            ];
            for (number, (cookies, status)) in rows.iter().enumerate() {
                let headers: Vec<(&str, &str)> =
                    cookies.iter().map(|value| ("cookie", &**value)).collect();
                let answer = send(&stage.app, request("/orders", &headers)).await;
                let shown = cookies.join(" | ").replace(&token, "TOKEN");
                let name = format!("{env} {number}, {shown}");
                faults.extend(fault(&name, &answer, *status));
            }
            let good = rows.iter().filter(|(_, status)| *status == 200).count();
            if stage.runs.count() != good {
                faults.push(format!("{env}: the route ran {} times", stage.runs.count()));
            }
        }
        assert_no_faults(&faults);
    });
}

#[test]
fn t015_01_requirestaff_returns_403_forbidden_when_the_permission_is_missing() {
    run("silent", async {
        let stage = Stage::new();
        let holds = |permissions: Value| json!({ "permissions": permissions });
        let mut rows = vec![
            ("another", holds(json!(["stock.view"])), 403),
            ("none", holds(json!([])), 403),
            ("the start", holds(json!(["orders"])), 403),
            ("more", holds(json!(["orders.view.all"])), 403),
            ("capitals", holds(json!(["ORDERS.VIEW"])), 403),
            ("a star", holds(json!(["*", "orders.*"])), 403),
            ("two in one", holds(json!(["stock.view orders.view"])), 403),
            ("second", holds(json!(["stock.view", "orders.view"])), 200),
        ];
        // The role gives nothing: only the list in the token does.
        rows.push((
            "an owner without it",
            json!({ "role": "owner", "permissions": ["stock.view"] }),
            403,
        ));
        assert_no_faults(&stage.faults("/orders", &rows).await);
    });
}

#[test]
fn t015_01_requirestaff_returns_401_session_expired_for() {
    let secrets = RefCell::new(Vec::new());
    let lines = run("info", async {
        let stage = Stage::new();
        let rows = [
            ("an expired token", json!({ "exp": from_now(-120) })),
            ("a wrong audience", json!({ "aud": "service" })),
            ("a PIN token", json!({ "aud": "pin-confirmation" })),
            ("a wrong issuer", json!({ "iss": "https://evil.test" })),
            (
                "no venue and role",
                json!({ "venue_id": null, "role": null }),
            ),
            ("no venue", json!({ "venue_id": null })),
            ("no role", json!({ "role": null })),
            ("an empty venue", json!({ "venue_id": "" })),
            ("an empty role", json!({ "role": "" })),
            ("a venue that is a number", json!({ "venue_id": 1 })),
            ("a role that is a list", json!({ "role": ["owner"] })),
            ("no permissions", json!({ "permissions": null })),
            (
                "permissions that are a text",
                json!({ "permissions": "orders.view" }),
            ),
            (
                "permissions that are an object",
                json!({ "permissions": { "orders.view": true } }),
            ),
            (
                "a permission that is a number",
                json!({ "permissions": ["orders.view", 1] }),
            ),
            // It could not be ended early.
            ("no session", json!({ "sid": null })),
            ("an empty session", json!({ "sid": "" })),
            ("a session that is a number", json!({ "sid": 1 })),
            ("a device that is a number", json!({ "dev": 1 })),
            ("a staff id that is a number", json!({ "stf": 1 })),
            ("a name that is a number", json!({ "name": 1 })),
        ];
        let mut tokens: Vec<(&str, String)> = rows
            .into_iter()
            .map(|(name, changes)| (name, stage.token(changes)))
            .collect();
        let stranger = TestKey::new("unknown").token(&staff_claims());
        tokens.push(("an unknown kid", stranger));
        tokens.push(("garbage", "not-a-jwt-but-secret".to_string()));

        let none = send(&stage.app, request("/orders", &[])).await;
        let mut faults = Vec::from_iter(fault("no cookie", &none, 401));
        for (name, token) in tokens {
            let answer = stage.get("/orders", &token).await;
            faults.extend(fault(name, &answer, 401));
            secrets.borrow_mut().push(token);
        }
        assert_no_faults(&faults);
        assert_eq!(stage.runs.count(), 0);

        let good = stage.token(json!({}));
        assert_eq!(stage.get("/orders", &good).await.status, 200);
        let key = stage.key.public();
        secrets.borrow_mut().extend([good, key.x, key.y]);
    });

    // The log says why, each time with other words, and never shows a token or a key.
    let mut refusals = lines.clone();
    refusals.retain(|line| line["msg"] == "token refused");
    let reasons: BTreeSet<&str> = refusals
        .iter()
        .filter_map(|line| line["reason"].as_str())
        .collect();
    assert!(reasons.len() >= 3, "reasons: {reasons:?}");
    let log = json!(lines).to_string();
    for secret in secrets.take() {
        // Of a token its claims and its signature; the header is no secret.
        for part in secret.split('.').skip(secret.matches('.').count().min(1)) {
            assert!(!log.contains(part), "the log shows {part}");
        }
    }
}

// one line for each refusal; a stranger writes the header of a token, so none of its words get in
#[test]
fn reason_of_a_refusal_is_a_word_of_our_own() {
    const PLANTED: &str = "leak-me";
    let stage = Stage::new();
    stage.ended.end("ended");
    let good = stage.token(json!({}));
    let unsigned = good.rsplit_once('.').map_or("", |(unsigned, _)| unsigned);
    let header = |header: Value| stage.key.token_with(&header.to_string(), &staff_claims());

    let mut faults = Vec::new();
    for (name, token, reason) in [
        ("garbage", PLANTED.to_string(), "malformed"),
        ("no kid", header(json!({ "alg": "ES256" })), "malformed"),
        (
            "an alg that nobody knows",
            header(json!({ "alg": PLANTED, "kid": "key-1" })),
            "malformed",
        ),
        (
            "another alg",
            header(json!({ "alg": "HS256", "kid": "key-1" })),
            "algorithm",
        ),
        (
            "an unknown kid",
            TestKey::new(PLANTED).token(&staff_claims()),
            "unknown_kid",
        ),
        (
            "another key with the same kid",
            TestKey::new("key-1").token(&staff_claims()),
            "signature",
        ),
        ("half a signature", format!("{unsigned}.AAAA"), "signature"),
        (
            "expired",
            stage.token(json!({ "exp": from_now(-120) })),
            "expired",
        ),
        (
            "nbf in the future",
            stage.token(json!({ "nbf": from_now(120) })),
            "not_yet_valid",
        ),
        (
            "another issuer",
            stage.token(json!({ "iss": PLANTED })),
            "issuer",
        ),
        (
            "another audience",
            stage.token(json!({ "aud": PLANTED })),
            "audience",
        ),
        ("no exp", stage.token(json!({ "exp": null })), "claims"),
        (
            "no session",
            stage.token(json!({ "sid": null, "name": PLANTED })),
            "claims",
        ),
        (
            "a role that is a list",
            stage.token(json!({ "role": [PLANTED] })),
            "claims",
        ),
        (
            "an ended session",
            stage.token(json!({ "sid": "ended" })),
            "session_ended",
        ),
    ] {
        faults.extend(reason_fault(&stage, name, &token, reason, PLANTED));
    }
    // A server that has read no key yet.
    let source = Source::new(&[]);
    source.set(Mode::Down, Vec::new());
    let app = service(
        Some(auth(&source, stage.ended.clone(), "development")),
        stage.runs.routes(),
    );
    let no_keys = Stage { app, ..stage };
    faults.extend(reason_fault(&no_keys, "no keys", &good, "no_keys", PLANTED));
    assert_no_faults(&faults);
}

/// None when the log has one line `token refused` with this reason and nowhere the planted text.
fn reason_fault(
    stage: &Stage,
    name: &str,
    token: &str,
    reason: &str,
    planted: &str,
) -> Option<String> {
    let mut status = 0;
    let lines = run("debug", async {
        status = stage.get("/orders", token).await.status;
    });
    let refusals = lines.iter().filter(|line| line["msg"] == "token refused");
    let reasons: Vec<&Value> = refusals.map(|line| &line["reason"]).collect();
    let is_planted = json!(lines).to_string().contains(planted);
    let is_right = status == 401 && reasons == [reason] && !is_planted;
    (!is_right)
        .then(|| format!("{name}: {status} {reasons:?}, not {reason}; has the text: {is_planted}"))
}

// it is a failed read like any other, and the text of a panic can hold anything
#[test]
fn key_source_that_panics_is_one_warning_without_the_text_of_the_panic() {
    let lines = run("debug", async {
        let stage = Stage::new();
        let source = Source::new(&[]);
        source.set(Mode::Panics, Vec::new());
        let auth = auth(&source, stage.ended.clone(), "development");
        let app = service(Some(auth), stage.runs.routes());
        let cookie = format!("bp_s_at={}", stage.token(json!({})));
        let answer = get_with_cookie(&app, "/orders", &cookie).await;
        assert_eq!(answer.status, 401, "{}", answer.text);
    });
    let warnings = lines
        .iter()
        .filter(|line| line["msg"] == "public keys not read");
    let levels: Vec<&Value> = warnings.map(|line| &line["level"]).collect();
    assert_eq!(levels, [40], "{lines:#?}");
    let log = json!(lines).to_string();
    assert!(!log.contains(PANIC_TEXT), "{lines:#?}");
}

#[test]
fn t015_01_requirestaff_rejects_a_customer_token_with_401_session_expired() {
    run("silent", async {
        let stage = Stage::new();
        // Also one that claims everything a staff token has.
        let rows = [
            ("a customer", customer(), 401),
            ("with staff claims", json!({ "aud": "customer" }), 401),
        ];
        let mut faults = stage.faults("/orders", &rows).await;
        let cookie = format!("bp_c_at={}", stage.token(json!({})));
        let answer = get_with_cookie(&stage.app, "/orders", &cookie).await;
        faults.extend(fault("staff token, customer cookie", &answer, 401));
        assert_no_faults(&faults);
    });
}

#[test]
fn t015_01_requirestaff_does_not_accept_the_token_from_a_bearer_header() {
    run("silent", async {
        let stage = Stage::new();
        let token = stage.token(json!({}));
        let bearer = format!("Bearer {token}");
        let mut faults = Vec::new();
        for (name, path, headers) in [
            ("a bearer", "/orders", vec![("authorization", &*bearer)]),
            ("a header", "/orders", vec![("bp_s_at", &*token)]),
            ("the query", &*format!("/orders?bp_s_at={token}"), vec![]),
        ] {
            let answer = send(&stage.app, request(path, &headers)).await;
            faults.extend(fault(name, &answer, 401));
        }
        assert_no_faults(&faults);
        assert_eq!(stage.runs.count(), 0);
    });
}

#[test]
fn t015_01_requirestaff_does_not_trust_a_valid_gateway_header_without_a_valid_token() {
    run("silent", async {
        let stage = Stage::new();
        let claims = staff_with(json!({ "role": "owner" })).to_string();
        let bad = format!("bp_s_at={}", stage.token(json!({ "exp": from_now(-120) })));
        let mut faults = Vec::new();
        for header in ["x-bp-identity", "x-identity", "x-user"] {
            for value in [claims.clone(), STANDARD.encode(&claims), "user-1".into()] {
                for cookie in ["a=1", &bad] {
                    let headers = [(header, &*value), ("cookie", cookie)];
                    let answer = send(&stage.app, request("/orders", &headers)).await;
                    faults.extend(fault(header, &answer, 401));
                }
            }
        }
        // It does not change who a token names either.
        let good = format!("bp_s_at={}", stage.token(json!({})));
        let headers = [("x-bp-identity", &*claims), ("cookie", &*good)];
        let answer = send(&stage.app, request("/orders", &headers)).await;
        assert_no_faults(&faults);
        assert_eq!(answer.json()["role"], "waiter", "{}", answer.text);
    });
}

#[test]
fn t015_03_permissions_from_the_token_and_the_valkey_cache_works_without_a_cache_and_keeps_roles_of_other_venues()
 {
    run("silent", async {
        let stage = Stage::new();
        let without = json!({ "permissions": [] });
        let rows = [
            ("venue 1 with it", json!({}), 200),
            ("venue 1 without it", without.clone(), 403),
            ("venue 2", json!({ "venue_id": "venue-2" }), 200),
            (
                "venue 2 without it",
                json!({ "venue_id": "venue-2", "permissions": [] }),
                403,
            ),
            ("venue 1 again", json!({}), 200),
        ];
        assert_no_faults(&stage.faults("/orders", &rows).await);

        let token = stage.token(json!({ "venue_id": "venue-2" }));
        let answer = stage.get("/orders", &token).await;
        assert_eq!(answer.json()["venue_id"], "venue-2");
    });
}

#[test]
fn t015_01_requirecustomer_lets_a_customer_token_through() {
    run("silent", async {
        let mut faults = Vec::new();
        for (env, right, wrong) in [
            ("development", "bp_c_at", "__Host-bp_c_at"),
            ("production", "__Host-bp_c_at", "bp_c_at"),
        ] {
            let stage = Stage::in_env(env);
            let token = stage.token(customer_with(&json!({ "sid": "s1" })));
            for (cookie, status) in [(right, 200), (wrong, 401), ("bp_s_at", 401)] {
                let sent = format!("{cookie}={token}");
                let answer = get_with_cookie(&stage.app, "/me", &sent).await;
                faults.extend(fault(&format!("{env} {cookie}"), &answer, status));
                let json = answer.json();
                let got = ["kind", "id", "venue_id", "role", "session_id"].map(|name| &json[name]);
                if status == 200 && got != ["customer", "user-1", "", "", "s1"] {
                    faults.push(format!("{env}: {got:?}"));
                }
            }
        }
        assert_no_faults(&faults);
    });
}

#[test]
fn t015_01_requirecustomer_rejects_a_staff_token_and_a_missing_cookie() {
    run("silent", async {
        let stage = Stage::new();
        let rows = [
            ("a staff token", json!({}), 401),
            (
                "a PIN token",
                customer_with(&json!({ "aud": "pin-confirmation" })),
                401,
            ),
            (
                "an expired token",
                customer_with(&json!({ "exp": from_now(-120) })),
                401,
            ),
            ("no session", customer_with(&json!({ "sid": null })), 401),
            (
                "an empty session",
                customer_with(&json!({ "sid": "" })),
                401,
            ),
            (
                "a session that is a number",
                customer_with(&json!({ "sid": 1 })),
                401,
            ),
        ];
        let mut faults = stage.faults("/me", &rows).await;
        let none = send(&stage.app, request("/me", &[])).await;
        faults.extend(fault("no cookie", &none, 401));
        assert_no_faults(&faults);
        assert_eq!(stage.runs.count(), 0);
    });
}

#[test]
fn t015_04_gateway_header_in_the_guard_exposes_the_request_id_from_x_request_id_on_res_locals() {
    run("silent", async {
        let stage = Stage::new();
        let cookie = format!("bp_s_at={}", stage.token(json!({})));
        let headers = [("cookie", &*cookie), ("x-request-id", REQUEST_ID)];
        let answer = send(&stage.app, request("/orders", &headers)).await;
        assert_eq!(answer.json()["request_id"], REQUEST_ID, "{}", answer.text);
    });
}

#[test]
fn t015_06_tokens_without_a_subject_requirecustomer_and_requireservice_answer_401_when_sub_is_empty()
 {
    run("silent", async {
        let stage = Stage::new();
        let rows = [
            ("empty", customer_with(&json!({ "sub": "" })), 401),
            ("missing", customer_with(&json!({ "sub": null })), 401),
            ("a number", customer_with(&json!({ "sub": 1 })), 401),
        ];
        assert_no_faults(&stage.faults("/me", &rows).await);
    });
}

#[test]
fn t015_06_tokens_without_a_subject_requirestaff_answers_401_when_sub_is_empty() {
    run("silent", async {
        let stage = Stage::new();
        let rows = [
            ("empty", json!({ "sub": "" }), 401),
            ("missing", json!({ "sub": null }), 401),
            ("a number", json!({ "sub": 1 }), 401),
        ];
        let mut faults = stage.faults("/orders", &rows).await;
        faults.extend(stage.faults("/any-staff", &rows).await);
        assert_no_faults(&faults);
    });
}

#[test]
fn revoked_sessions_refuses_the_staff_and_customer_tokens_of_a_revoked_session_at_once_and_no_other()
 {
    run("silent", async {
        let stage = Stage::new();
        let staff = |session: &str| json!({ "sid": session });
        let customer = |session: &str| customer_with(&json!({ "sid": session }));
        let mut faults = stage.faults("/orders", &[("s1", staff("s1"), 200)]).await;
        faults.extend(stage.faults("/me", &[("s1", customer("s1"), 200)]).await);

        stage.ended.end("s1");

        let without = json!({ "sid": "s1", "permissions": [] });
        let rows = [
            ("s1, ended", staff("s1"), 401),
            ("s1, ended and without the permission", without, 401),
            ("s2", staff("s2"), 200),
            ("no session", json!({ "sid": null }), 401),
        ];
        faults.extend(stage.faults("/orders", &rows).await);
        faults.extend(stage.faults("/any-staff", &rows[..1]).await);
        let rows = [
            ("customer s1, ended", customer("s1"), 401),
            ("customer s2", customer("s2"), 200),
        ];
        faults.extend(stage.faults("/me", &rows).await);
        assert_no_faults(&faults);
    });
}

#[test]
fn revoked_sessions_refuses_the_request_when_the_denylist_cannot_be_read() {
    run("silent", async {
        let stage = Stage::new();
        let staff = json!({ "sid": "s1" });
        let customer = customer_with(&staff);
        let paths = [
            ("/orders", staff.clone()),
            ("/any-staff", staff.clone()),
            ("/me", customer.clone()),
        ];
        let mut faults = Vec::new();
        for (path, claims) in &paths {
            let row = (*path, claims.clone(), 200);
            faults.extend(stage.faults(path, &[row]).await);
        }
        stage.ended.broken.store(true, Ordering::SeqCst);
        for (path, claims) in &paths {
            let row = ("the list is broken", claims.clone(), 500);
            faults.extend(stage.faults(path, &[row]).await);
        }

        // The real list before and after it is filled.
        let list = Arc::new(SessionDenylist::new());
        let source = Source::new(&[&stage.key]);
        let runs = Runs::default();
        let gateway = auth(&source, list.clone(), "development");
        let app = service(Some(gateway.clone()), runs.routes());
        let cookie = format!("bp_s_at={}", stage.token(staff));
        let answer = get_with_cookie(&app, "/orders", &cookie).await;
        faults.extend(fault("the list is not filled", &answer, 500));
        list.fill(&[]);
        let answer = get_with_cookie(&app, "/orders", &cookie).await;
        faults.extend(fault("the list is filled", &answer, 200));

        // A service that forgot its `auth` lets nobody in.
        let runs = Runs::default();
        let app = service(None, runs.routes());
        let cookies = format!("{cookie}; bp_c_at={}", stage.token(customer));
        for (path, _) in &paths {
            for cookie in ["a=1", &cookies] {
                let answer = get_with_cookie(&app, path, cookie).await;
                faults.extend(fault(&format!("{path} without auth"), &answer, 500));
            }
        }
        // Also not one whose identity a layer has put into the extensions.
        let signed_in = request("/orders", &[("cookie", &cookies)]);
        let staff = gateway.staff(signed_in.headers()).await;
        let staff = staff.expect("the staff cookie is good");
        let customer = gateway.customer(signed_in.headers()).await;
        let customer = customer.expect("the customer cookie is good");
        let rows = [
            ("/orders", &staff),
            ("/any-staff", &staff),
            ("/me", &customer),
        ];
        for (path, identity) in rows {
            let app = service(None, runs.routes().layer(Extension(identity.clone())));
            let answer = send(&app, request(path, &[])).await;
            let name = format!("{path} without auth, with an identity");
            faults.extend(fault(&name, &answer, 500));
        }
        assert_no_faults(&faults);
        assert_eq!(runs.count(), 0, "without auth");
    });
}

fn without_request_id(answer: &Answer) -> Value {
    let mut body = answer.json();
    if let Some(members) = body.as_object_mut() {
        members.remove("request_id");
    }
    body
}
