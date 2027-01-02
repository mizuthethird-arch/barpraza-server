//! The checks of a route that changes something: the CSRF pair and the PIN. And an answer with a
//! code that only one module has.

#[allow(dead_code)] // Each test program uses only a part of these.
mod auth_tools;
#[allow(dead_code)]
mod http_tools;

use std::sync::Arc;

use auth_tools::{ISSUER, Mode, Source, TestKey, assert_no_faults, from_now, staff_with, with};
use axum::body::to_bytes;
use axum::http::header::COOKIE;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use http_tools::{Answer, error, run};
use kernel::auth::{Auth, AuthCookies, Identity, SessionDenylist, TokenVerifier};
use kernel::error::AppError;
use kernel::http::{CsrfOptions, csrf, pin_guard, read_cookie, refuse};
use serde_json::{Value, json};

const ADMIN: &str = "https://admin.bar.test";
const SHOP: &str = "https://shop.bar.test";
const TOKEN: &str = "Zm9v-token_1";

/// Each pair is a header of its own.
fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
    let value = |text: &str| HeaderValue::from_bytes(text.as_bytes()).expect("a valid header");
    let mut headers = HeaderMap::new();
    for (name, text) in pairs {
        headers.append(HeaderName::from_static(name), value(text));
    }
    headers
}

async fn read(response: Response) -> Answer {
    let (head, body) = response.into_parts();
    let bytes = to_bytes(body, 1024).await.expect("the body can be read");
    Answer {
        status: head.status.as_u16(),
        headers: head.headers,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

/// None when the check let the request pass, or refused it with exactly this error.
async fn fault(
    name: &str,
    result: Result<(), AppError>,
    refusal: Option<&Value>,
) -> Option<String> {
    let found = match result {
        Ok(()) => None,
        Err(error) => {
            let answer = read(error.into_response()).await;
            Some(format!("{} {}", answer.status, answer.json()))
        }
    };
    let expected = refusal.map(|body| format!("403 {body}"));
    let text = |result: Option<String>| result.unwrap_or_else(|| "it passed".to_string());
    (found != expected).then(|| format!("{name}: {}, not {}", text(found), text(expected)))
}

// with the name of the cookie that belongs to the environment
#[test]
fn csrf_lets_the_right_pair_with_an_allowed_origin_through() {
    run("silent", async {
        let blocked = error("csrf", "Request blocked");
        let mut faults = Vec::new();
        for (env, right, wrong) in [
            ("development", "bp_csrf", "__Host-bp_csrf"),
            ("test", "bp_csrf", "__Host-bp_csrf"),
            ("production", "__Host-bp_csrf", "bp_csrf"),
        ] {
            let origins = [ADMIN, SHOP].map(String::from).to_vec();
            let options = CsrfOptions::for_env(origins, env);
            for (cookie, origin, refusal) in [
                (right, ADMIN, None),
                (right, SHOP, None),
                (wrong, ADMIN, Some(&blocked)),
            ] {
                let cookie = format!("a=1; {cookie}={TOKEN}");
                let sent = [
                    ("origin", origin),
                    ("cookie", &cookie),
                    ("x-csrf-token", TOKEN),
                ];
                let result = csrf(&headers(&sent), &options);
                let name = format!("{env}, {origin}, {cookie}");
                faults.extend(fault(&name, result, refusal).await);
            }
        }
        assert_no_faults(&faults);
    });
}

#[test]
fn csrf_refuses_every_other_request() {
    run("silent", async {
        let origins = |list: &[&str]| {
            let list = list.iter().map(ToString::to_string).collect();
            CsrfOptions::for_env(list, "test")
        };
        let options = origins(&[ADMIN, SHOP]);
        let good = format!("bp_csrf={TOKEN}");
        let (origin, token) = (("origin", ADMIN), ("x-csrf-token", TOKEN));
        let cookie = ("cookie", &*good);
        let blocked = error("csrf", "Request blocked");

        let mut faults = Vec::new();
        for (name, sent) in [
            ("nothing", vec![]),
            ("no origin", vec![cookie, token]),
            ("no cookie", vec![origin, token]),
            ("no header", vec![origin, cookie]),
            ("only the origin", vec![origin]),
            (
                "both empty",
                vec![origin, ("cookie", "bp_csrf="), ("x-csrf-token", "")],
            ),
            (
                "an empty cookie and no header",
                vec![origin, ("cookie", "bp_csrf=")],
            ),
            ("two origins", vec![origin, ("origin", SHOP), cookie, token]),
            (
                "a strange origin behind a good one",
                vec![origin, ("origin", "https://evil.test"), cookie, token],
            ),
            (
                "two tokens",
                vec![origin, cookie, token, ("x-csrf-token", "x")],
            ),
            (
                "the cookie twice, the first one is wrong",
                vec![origin, ("cookie", "bp_csrf=x"), cookie, token],
            ),
        ] {
            let result = csrf(&headers(&sent), &options);
            faults.extend(fault(name, result, Some(&blocked)).await);
        }
        for other in [
            "",
            "null",
            "https://evil.test",
            "http://admin.bar.test",
            "https://admin.bar.test:8443",
            "https://admin.bar.test:443",
            "https://admin.bar.test/",
            "https://admin.bar.test/login",
            "https://admin.bar.test.evil.test",
            "https://x.admin.bar.test",
            "HTTPS://ADMIN.BAR.TEST",
            "https://admin.bar.test, https://shop.bar.test",
            "admin.bar.test",
            "*",
        ] {
            let result = csrf(&headers(&[("origin", other), cookie, token]), &options);
            faults.extend(fault(&format!("the origin {other:?}"), result, Some(&blocked)).await);
        }
        for other in [
            "Zm9v-token_2",
            "Zm9v-token_",
            "Zm9v-token_12",
            "ZM9V-TOKEN_1",
        ] {
            let result = csrf(
                &headers(&[origin, cookie, ("x-csrf-token", other)]),
                &options,
            );
            faults.extend(fault(&format!("the token {other:?}"), result, Some(&blocked)).await);
        }
        // An empty setting allows nobody, also not a request without an origin.
        for (name, list) in [("an empty list", &[][..]), ("a list with nothing", &[""])] {
            for sent in [
                vec![origin, cookie, token],
                vec![cookie, token],
                vec![("origin", ""), cookie, token],
            ] {
                let result = csrf(&headers(&sent), &origins(list));
                faults.extend(fault(name, result, Some(&blocked)).await);
            }
        }
        assert_no_faults(&faults);
    });
}

// the tests of `auth_guards` hold the other rows: they read the staff cookie with it
#[test]
fn read_cookie_gives_the_first_value_of_a_name_whole() {
    let mut faults = Vec::new();
    for (sent, expected) in [
        (&["id=abc"][..], Some("abc")),
        (&["id=a=b=="], Some("a=b==")),
        (&["id==a"], Some("=a")),
        (&["a=1", "b=2; id=3"], Some("3")),
        (&["id=1", "id=2"], Some("1")),
        // Empty is there, and it is the first one.
        (&["id=; id=2"], Some("")),
        // As the original: a name without `=` has an empty value.
        (&["id"], Some("")),
        (&["id=%20a+b"], Some("%20a+b")),
        (&["id2=1; ID=2; a=id"], None),
        (&["a=1"], None),
        (&[], None),
    ] {
        let pairs: Vec<_> = sent.iter().map(|value| ("cookie", *value)).collect();
        let headers = headers(&pairs);
        let found = read_cookie(&headers, "id");
        if found != expected {
            faults.push(format!("{sent:?}: {found:?}, not {expected:?}"));
        }
    }
    // Not UTF-8: nobody can read the first value, and the second one of the name does not count. In
    // another cookie such bytes hide nothing.
    for (sent, expected) in [(&b"id=\xff; id=2"[..], None), (b"a=\xff; id=1", Some("1"))] {
        let value = HeaderValue::from_bytes(sent).expect("a valid header");
        let headers = HeaderMap::from_iter([(COOKIE, value)]);
        let found = read_cookie(&headers, "id");
        if found != expected {
            let sent = sent.escape_ascii();
            faults.push(format!("{sent}: {found:?}, not {expected:?}"));
        }
    }
    assert_no_faults(&faults);
}

/// A staff member with a session, and what signs and checks the proof of the PIN.
struct Stage {
    key: TestKey,
    source: Arc<Source>,
    verifier: Arc<TokenVerifier>,
    refused: Value,
}

impl Stage {
    fn new() -> Self {
        let key = TestKey::new("key-1");
        let source = Source::new(&[&key]);
        Self {
            verifier: Arc::new(TokenVerifier::new(ISSUER, source.clone())),
            source,
            key,
            refused: error("pin_required", "Confirm your PIN to make this change"),
        }
    }

    /// Only `Auth` makes an identity, so it comes from a real token.
    async fn identity(&self, claims: &Value) -> Result<Identity, AppError> {
        let ended = SessionDenylist::new();
        ended.fill(&[]);
        let cookies = AuthCookies {
            staff: "s",
            customer: "c",
        };
        let auth = Auth::new(self.verifier.clone(), Arc::new(ended), cookies);
        let cookie = format!("s={}", self.key.token(claims));
        auth.staff(&headers(&[("cookie", &cookie)])).await
    }

    async fn anna(&self) -> Identity {
        let claims = staff_with(json!({ "stf": "anna", "sid": "s1" }));
        let identity = self.identity(&claims).await;
        identity.expect("the identity of T009 is built")
    }

    /// The proof that Anna has typed her PIN, with these changes.
    fn proof(&self, changes: Value) -> String {
        let claims = json!({
            "iss": ISSUER,
            "aud": "pin-confirmation",
            "sub": "user-1",
            "stf": "anna",
            "sid": "s1",
            "iat": from_now(-10),
            "exp": from_now(120),
        });
        self.key.token(&with(claims, &changes))
    }

    /// The fault of a request with these proofs, each in a header of its own.
    async fn fault(
        &self,
        name: &str,
        identity: &Identity,
        proofs: &[&str],
        passes: bool,
    ) -> Option<String> {
        let sent: Vec<_> = proofs.iter().map(|p| ("x-pin-confirmation", *p)).collect();
        let result = pin_guard(&headers(&sent), identity, &self.verifier).await;
        fault(name, result, (!passes).then_some(&self.refused)).await
    }
}

// twice: a proof is good for its whole time
#[test]
fn pin_guard_lets_the_proof_of_this_staff_member_and_session_through() {
    run("silent", async {
        let stage = Stage::new();
        let anna = stage.anna().await;
        let proof = stage.proof(json!({}));
        let mut faults = Vec::new();
        for name in ["the first time", "the second time"] {
            faults.extend(stage.fault(name, &anna, &[&proof], true).await);
        }
        assert_no_faults(&faults);
    });
}

#[test]
fn pin_guard_refuses_every_other_request() {
    run("silent", async {
        let stage = Stage::new();
        let anna = stage.anna().await;
        let good = stage.proof(json!({}));
        let own_session = stage
            .key
            .token(&staff_with(json!({ "stf": "anna", "sid": "s1" })));
        let stranger = TestKey::new("key-1").token(&json!({
            "iss": ISSUER, "aud": "pin-confirmation", "stf": "anna", "sid": "s1",
            "exp": from_now(120),
        }));
        let mut faults = Vec::new();
        for (name, proof) in [
            ("an empty header", String::new()),
            ("garbage", "1234".to_string()),
            ("with Bearer", format!("Bearer {good}")),
            ("the token of the session", own_session),
            ("the key of a stranger", stranger),
            (
                "another audience",
                stage.proof(json!({ "aud": "customer" })),
            ),
            ("expired", stage.proof(json!({ "exp": from_now(-120) }))),
            ("without an end", stage.proof(json!({ "exp": null }))),
            (
                "another issuer",
                stage.proof(json!({ "iss": "https://evil.test" })),
            ),
            ("of somebody else", stage.proof(json!({ "stf": "ben" }))),
            ("in capitals", stage.proof(json!({ "stf": "ANNA" }))),
            ("of nobody", stage.proof(json!({ "stf": null }))),
            ("of a list", stage.proof(json!({ "stf": ["anna"] }))),
            // It would be good in every session of Anna.
            ("without a session", stage.proof(json!({ "sid": null }))),
            ("of another session", stage.proof(json!({ "sid": "s2" }))),
            ("of an empty session", stage.proof(json!({ "sid": "" }))),
            (
                "of a session that is a number",
                stage.proof(json!({ "sid": 1 })),
            ),
        ] {
            faults.extend(stage.fault(name, &anna, &[&proof], false).await);
        }
        let other = stage.proof(json!({ "stf": "ben" }));
        for (name, proofs) in [
            ("no header", &[][..]),
            ("two headers", &[&*good, &*other]),
            ("two headers, the good one last", &[&*other, &*good]),
        ] {
            faults.extend(stage.fault(name, &anna, proofs, false).await);
        }

        // An identity without a staff id: nobody can confirm for it, also not a proof without one.
        let empty = stage.proof(json!({ "stf": "" }));
        let without = stage.proof(json!({ "stf": null }));
        for staff_id in [Value::Null, json!("")] {
            let claims = staff_with(json!({ "stf": staff_id, "sid": "s1" }));
            let nobody = stage
                .identity(&claims)
                .await
                .expect("any staff may come in");
            for (proof_name, proof) in [("good", &good), ("without", &without), ("empty", &empty)] {
                let name = format!("an identity with the staff id {staff_id}, proof {proof_name}");
                faults.extend(stage.fault(&name, &nobody, &[proof], false).await);
            }
        }

        // No key was ever read, so nobody knows if the proof is good.
        let down = Stage::new();
        let anna = down.anna().await;
        down.source.set(Mode::Down, Vec::new());
        let verifier = TokenVerifier::new(ISSUER, down.source.clone());
        let proof = down.proof(json!({}));
        let sent = headers(&[("x-pin-confirmation", &proof)]);
        let result = pin_guard(&sent, &anna, &verifier).await;
        faults.extend(fault("identity is down", result, Some(&down.refused)).await);
        assert_no_faults(&faults);
    });
}

#[test]
fn refuse_answers_with_a_status_and_a_code_of_its_own() {
    run("silent", async {
        let mut faults = Vec::new();
        for (status, code, message) in [
            (StatusCode::CONFLICT, "order_closed", "The order is closed"),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "no_stock",
                "No \"Ü\" 🍺\n",
            ),
            (StatusCode::FORBIDDEN, "pin_required", ""),
        ] {
            let answer = read(refuse(status, code, message)).await;
            let is_json = answer.headers.get("content-type");
            let is_json = is_json.is_some_and(|value| value == "application/json");
            let body = error(code, message);
            if answer.status != status.as_u16() || answer.json() != body || !is_json {
                faults.push(format!("{code}: {} {}", answer.status, answer.text));
            }
        }
        assert_no_faults(&faults);
    });
}
