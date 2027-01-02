//! The token check. The cases are those of `jwks.test.ts`.

mod auth_tools;

use std::sync::Arc;
use std::time::Duration;

use auth_tools::{
    ISSUER, Mode, Source, TestKey, assert_no_faults, from_hex, from_now, signed, staff_claims,
    staff_with, unsigned,
};
use jsonwebtoken::{Algorithm, EncodingKey};
use kernel::auth::{Audience, PublicKey, TokenVerifier};
use serde_json::{Value, json};
use tokio::task::JoinSet;
use tokio::time::{Instant, advance, sleep, timeout};

const REFUSED: &str = "session_expired: Session expired";

#[tokio::test(start_paused = true)]
async fn t015_02_jwks_token_verifier_accepts_a_valid_es256_token_and_returns_its_claims() {
    let key = TestKey::new("key-1");
    let source = Source::new(&[]);
    // A key that nobody can use does not take the good one away.
    source.set(Mode::Up, [broken_keys(), vec![key.public()]].concat());
    let verifier = verifier(&source);

    let token = key.token(&staff_claims());
    let claims = verifier.verify(&token, Audience::Staff).await;
    let claims = claims.expect("the token is good");
    assert_eq!(claims["sub"], "user-1");
    assert_eq!(claims["venue_id"], "venue-1");

    let audiences = [
        ("staff", Audience::Staff),
        ("customer", Audience::Customer),
        ("pin-confirmation", Audience::PinConfirmation),
    ];
    let mut faults = Vec::new();
    for (name, _) in audiences {
        let token = key.token(&staff_with(json!({ "aud": name })));
        for (wanted, audience) in audiences {
            let expected = if name == wanted { "ok" } else { REFUSED };
            let result = check(&verifier, &token, audience).await;
            if result != expected {
                faults.push(format!("a token for {name} as {wanted}: {result}"));
            }
        }
    }
    assert_no_faults(&faults);
}

#[tokio::test(start_paused = true)]
async fn t015_02_jwks_token_verifier_caches_the_key_set_between_verifications() {
    let (old, new) = (TestKey::new("key-1"), TestKey::new("key-2"));
    let source = Source::new(&[&old]);
    let verifier = Arc::new(verifier(&source));
    let token = old.token(&staff_claims());

    // Fifty at the same moment wait for one read.
    assert_eq!(check_50(&verifier, &token).await, ["ok"]);
    assert_eq!(source.reads(), 1, "the first fifty");

    source.set(Mode::Up, vec![new.public()]);
    advance(Duration::from_secs(590)).await;
    assert_eq!(check(&verifier, &token, Audience::Staff).await, "ok");
    assert_eq!(source.reads(), 1, "before the 10 minutes are over");

    // Now the old key is gone.
    advance(Duration::from_secs(11)).await;
    let token = new.token(&staff_claims());
    assert_eq!(check_50(&verifier, &token).await, ["ok"]);
    assert_eq!(source.reads(), 2, "after 10 minutes");
    let token = old.token(&staff_claims());
    assert_eq!(check(&verifier, &token, Audience::Staff).await, REFUSED);
}

#[tokio::test(start_paused = true)]
async fn t015_02_jwks_token_verifier_refetches_the_key_set_when_the_token_has_an_unknown_kid() {
    let (key, rotated) = (TestKey::new("key-1"), TestKey::new("key-2"));
    let source = Source::new(&[&key]);
    let verifier = Arc::new(verifier(&source));
    let token = key.token(&staff_claims());
    assert_eq!(check(&verifier, &token, Audience::Staff).await, "ok");

    source.set(Mode::Up, vec![key.public(), rotated.public()]);
    advance(Duration::from_secs(31)).await;
    let rotated = rotated.token(&staff_claims());
    assert_eq!(check_50(&verifier, &rotated).await, ["ok"]);
    assert_eq!(source.reads(), 2, "one read for the new kid");

    // A stranger with a new kid each time makes one read in 30 s, and holds up nobody.
    advance(Duration::from_secs(29)).await;
    for number in 0..20 {
        let stranger = TestKey::new(&format!("stranger-{number}"));
        let stranger = stranger.token(&staff_claims());
        assert_eq!(check(&verifier, &stranger, Audience::Staff).await, REFUSED);
    }
    assert_eq!(check(&verifier, &token, Audience::Staff).await, "ok");
    assert_eq!(source.reads(), 2, "29 s later");

    advance(Duration::from_secs(2)).await;
    let stranger = TestKey::new("stranger").token(&staff_claims());
    assert_eq!(check_50(&verifier, &stranger).await, [REFUSED]);
    assert_eq!(source.reads(), 3, "31 s later");
}

#[tokio::test(start_paused = true)]
async fn t015_02_jwks_token_verifier_rejects_with_401_session_expired() {
    let key = TestKey::new("key-1");
    let source = Source::new(&[&key]);
    let good = key.token(&staff_claims());
    let parts: Vec<&str> = good.split('.').collect();
    let [header, claims, signature] = parts[..] else {
        panic!("a token has three parts");
    };
    let owner = key.token(&staff_with(json!({ "role": "owner" })));
    let owner_claims = owner.split('.').nth(1).expect("a token has claims");
    let long_kid = "k".repeat(10_000);
    let es384 = json!({ "alg": "ES384", "kid": "key-1" }).to_string();
    let es256 = json!({ "alg": "ES256", "kid": "key-1" }).to_string();

    let changed = |changes: Value| key.token(&staff_with(changes));
    let with_header = |header: &str| key.token_with(header, &staff_claims());
    let stranger = |kid: &str| TestKey::new(kid).token(&staff_claims());
    let rows = [
        // The rows of the original.
        ("an unknown kid", stranger("other")),
        ("a wrong audience", changed(json!({ "aud": "customer" }))),
        (
            "a wrong issuer",
            changed(json!({ "iss": "https://evil.test" })),
        ),
        (
            "an expired token",
            changed(json!({ "exp": from_now(-120) })),
        ),
        ("another key with the same kid", stranger("key-1")),
        ("garbage", "not-a-jwt".to_string()),
        // The shape.
        ("nothing", String::new()),
        ("three empty parts", "..".to_string()),
        ("no signature", format!("{header}.{claims}.")),
        ("two parts", format!("{header}.{claims}")),
        ("four parts", format!("{good}.{signature}")),
        ("half a signature", good[..good.len() - 43].to_string()),
        ("a space before it", format!(" {good}")),
        (
            "other claims under the signature",
            format!("{header}.{owner_claims}.{signature}"),
        ),
        // The algorithm and the key.
        (
            "alg none",
            format!(
                "{}.",
                unsigned(r#"{"alg":"none","kid":"key-1"}"#, &staff_claims())
            ),
        ),
        (
            "alg none with a good signature",
            with_header(r#"{"alg":"none","kid":"key-1"}"#),
        ),
        ("no alg", with_header(r#"{"kid":"key-1"}"#)),
        ("ES384 in the header only", with_header(&es384)),
        (
            "ES384",
            signed(&es384, &staff_claims(), &p384_key(), Algorithm::ES384),
        ),
        (
            "ES256 with a key of P-384",
            signed(&es256, &staff_claims(), &p384_key(), Algorithm::ES384),
        ),
        ("no kid", with_header(r#"{"alg":"ES256"}"#)),
        (
            "a kid that is a number",
            with_header(r#"{"alg":"ES256","kid":1}"#),
        ),
        (
            "two kids",
            TestKey::new("key-1").token_with(
                r#"{"alg":"ES256","kid":"key-1","kid":"other"}"#,
                &staff_claims(),
            ),
        ),
        ("a kid of 10,000 signs", stranger(&long_kid)),
        // The claims, all signed by the right key.
        ("no exp", changed(json!({ "exp": null }))),
        (
            "exp as a text",
            changed(json!({ "exp": from_now(600).to_string() })),
        ),
        ("exp below zero", changed(json!({ "exp": -1 }))),
        (
            "nbf in the future",
            changed(json!({ "nbf": from_now(120) })),
        ),
        ("nbf as a text", changed(json!({ "nbf": "0" }))),
        ("no aud", changed(json!({ "aud": null }))),
        (
            "a list of other audiences",
            changed(json!({ "aud": ["customer", "service"] })),
        ),
        ("an empty list as aud", changed(json!({ "aud": [] }))),
        ("aud in capitals", changed(json!({ "aud": "STAFF" }))),
        ("no iss", changed(json!({ "iss": null }))),
        (
            "iss as a list",
            changed(json!({ "iss": [ISSUER, "https://evil.test"] })),
        ),
        (
            "iss with a slash more",
            changed(json!({ "iss": format!("{ISSUER}/") })),
        ),
        ("claims that are a list", key.token(&json!([1]))),
    ];

    let mut faults = Vec::new();
    for (name, token) in rows {
        let result = check(&verifier(&source), &token, Audience::Staff).await;
        if result != REFUSED {
            faults.push(format!("{name}: {result}"));
        }
    }
    assert_no_faults(&faults);
}

#[tokio::test(start_paused = true)]
async fn t015_02_jwks_token_verifier_rejects_a_token_signed_with_hs256() {
    let key = TestKey::new("key-1");
    let source = Source::new(&[&key]);
    let public = key.public();
    let jwk = json!({ "kty": "EC", "crv": "P-256", "x": public.x, "y": public.y });
    let jwk = jwk.to_string();

    let mut faults = Vec::new();
    // Who takes the algorithm from the token checks it with the public key as the secret.
    for (name, secret) in [
        ("any secret", "s".repeat(32).as_bytes()),
        ("the public point", &key.point),
        ("the public point without its first byte", &key.point[1..]),
        ("x as a text", public.x.as_bytes()),
        ("the public JWK", jwk.as_bytes()),
        ("nothing", b""),
    ] {
        let secret = EncodingKey::from_secret(secret);
        for header in [r#"{"alg":"HS256"}"#, r#"{"alg":"HS256","kid":"key-1"}"#] {
            let token = signed(header, &staff_claims(), &secret, Algorithm::HS256);
            let result = check(&verifier(&source), &token, Audience::Staff).await;
            if result != REFUSED {
                faults.push(format!("{name}, {header}: {result}"));
            }
        }
    }
    assert_no_faults(&faults);
}

#[tokio::test(start_paused = true)]
async fn t015_02_jwks_token_verifier_answers_session_expired_when_identity_is_down() {
    let (key, rotated) = (TestKey::new("key-1"), TestKey::new("key-2"));
    let token = key.token(&staff_claims());
    let mut faults = Vec::new();
    for (name, mode, keys) in [
        ("down", Mode::Down, Vec::new()),
        ("hangs", Mode::Hangs, Vec::new()),
        ("panics", Mode::Panics, Vec::new()),
        // Identity answers, but nobody can use what it says: that is a failed read too.
        ("an empty list", Mode::Up, Vec::new()),
        ("a list of broken keys", Mode::Up, broken_keys()),
    ] {
        let source = Source::new(&[]);
        source.set(mode, keys.clone());
        let verifier = Arc::new(verifier(&source));
        // All of them together, so that they do not wait one after the other.
        let results = check_50(&verifier, &token).await;
        if results != [REFUSED] {
            faults.push(format!("{name}, no keys yet: {results:?}"));
        }
        advance(Duration::from_millis(900)).await;
        check(&verifier, &token, Audience::Staff).await;
        if source.reads() != 1 {
            faults.push(format!("{name}: {} reads in 1 s", source.reads()));
        }

        // The 30 s are for a server with keys. Without any, nobody could sign in meanwhile.
        source.set(Mode::Up, vec![key.public()]);
        advance(Duration::from_millis(200)).await;
        let result = check(&verifier, &token, Audience::Staff).await;
        if result != "ok" {
            faults.push(format!("{name}, then up: {result}"));
        }

        // The old keys stay, and the source is not asked for each token.
        source.set(mode, keys);
        advance(Duration::from_secs(601)).await;
        let reads = source.reads();
        for _ in 0..3 {
            let results = check_50(&verifier, &token).await;
            if results != ["ok"] {
                faults.push(format!("{name}, old keys: {results:?}"));
            }
        }
        let reads = source.reads() - reads;
        if reads != 1 {
            faults.push(format!("{name}, old keys: {reads} reads for 150 tokens"));
        }

        source.set(Mode::Up, vec![rotated.public()]);
        advance(Duration::from_secs(31)).await;
        let new = rotated.token(&staff_claims());
        // The old token first: a failed read does not make its key fresh again, so it waits for the
        // next read. The new one would start that read by itself and hide the fault.
        for (token, expected) in [(&token, REFUSED), (&new, "ok")] {
            let result = check(&verifier, token, Audience::Staff).await;
            if result != expected {
                faults.push(format!("{name}, then new keys: {result}, not {expected}"));
            }
        }
    }
    assert_no_faults(&faults);
}

// else one caller that hangs up would lock everybody out until the next read is allowed
#[tokio::test(start_paused = true)]
async fn read_goes_on_when_the_caller_that_began_it_leaves() {
    let key = TestKey::new("key-1");
    let source = Source::new(&[&key]);
    let verifier = verifier(&source);
    let token = key.token(&staff_claims());

    let half_a_read = Duration::from_millis(5);
    let first = timeout(half_a_read, verifier.verify(&token, Audience::Staff)).await;
    assert!(first.is_err(), "the read takes 10 ms");
    assert_eq!(check(&verifier, &token, Audience::Staff).await, "ok");
    assert_eq!(
        source.reads(),
        1,
        "the second caller waits for the same read"
    );
}

// a stranger can start a read with any kid, and those who are signed in do not notice
#[tokio::test(start_paused = true)]
async fn source_that_hangs_holds_up_only_tokens_with_an_unknown_kid_and_for_5_s() {
    let key = TestKey::new("key-1");
    let source = Source::new(&[&key]);
    let verifier = Arc::new(verifier(&source));
    let token = key.token(&staff_claims());
    assert_eq!(check(&verifier, &token, Audience::Staff).await, "ok");

    source.set(Mode::Hangs, Vec::new());
    advance(Duration::from_secs(31)).await;
    let started = Instant::now();
    let (asks, unknown) = (verifier.clone(), TestKey::new("x").token(&staff_claims()));
    let stranger = tokio::spawn(async move {
        let result = check(&asks, &unknown, Audience::Staff).await;
        (result, started.elapsed())
    });
    for _ in 0..4 {
        sleep(Duration::from_secs(1)).await;
        let asked = Instant::now();
        assert_eq!(check(&verifier, &token, Audience::Staff).await, "ok");
        assert_eq!(asked.elapsed(), Duration::ZERO, "a known key waits");
        assert!(!stranger.is_finished(), "the read ended too early");
    }

    let (result, waited) = stranger.await.expect("the check does not panic");
    assert_eq!(result, REFUSED);
    assert!(waited >= Duration::from_secs(5), "only {waited:?}");
    assert_eq!(check(&verifier, &token, Audience::Staff).await, "ok");
    assert_eq!(source.reads(), 2, "one read for the stranger");
}

#[tokio::test(start_paused = true)]
async fn t015_06_clock_skew_accepts_a_token_expired_20_s_ago_with_the_default_30_s_skew() {
    let rows = [
        ("exp", -20, "ok"),
        ("exp", -40, REFUSED),
        ("nbf", 20, "ok"),
        ("nbf", 40, REFUSED),
    ];
    assert_no_faults(&skew_faults(|verifier| verifier, &rows).await);
}

#[tokio::test(start_paused = true)]
async fn t015_06_clock_skew_rejects_a_token_expired_20_s_ago_when_skew_is_5_s() {
    let rows = [
        ("exp", -20, REFUSED),
        ("exp", 60, "ok"),
        ("nbf", 20, REFUSED),
        ("nbf", -1, "ok"),
    ];
    assert_no_faults(&skew_faults(|verifier| verifier.clock_skew(5), &rows).await);
}

/// Each row is a claim, its seconds from now and what the check says.
async fn skew_faults(
    setup: impl Fn(TokenVerifier) -> TokenVerifier,
    rows: &[(&str, i64, &str)],
) -> Vec<String> {
    let key = TestKey::new("key-1");
    let verifier = setup(verifier(&Source::new(&[&key])));
    let mut faults = Vec::new();
    for (claim, seconds, expected) in rows {
        let claims = staff_with(json!({ *claim: from_now(*seconds) }));
        let result = check(&verifier, &key.token(&claims), Audience::Staff).await;
        if result != *expected {
            faults.push(format!("{claim} {seconds} s from now: {result}"));
        }
    }
    faults
}

fn verifier(source: &Arc<Source>) -> TokenVerifier {
    TokenVerifier::new(ISSUER, source.clone())
}

/// Keys that nobody can use.
fn broken_keys() -> Vec<PublicKey> {
    [("bad", "!"), ("long", &*"A".repeat(64)), ("none", "")]
        .map(|(kid, x)| PublicKey {
            kid: kid.to_string(),
            x: x.to_string(),
            y: x.to_string(),
        })
        .to_vec()
}

/// `ok`, or the code and the message of the error. A read of the keys has 5 s, so each answer is
/// there a little later.
async fn check(verifier: &TokenVerifier, token: &str, audience: Audience) -> String {
    // On the paused clock: nobody really waits.
    let limit = Duration::from_millis(5100);
    match timeout(limit, verifier.verify(token, audience)).await {
        Err(_) => "no answer after 5 s".to_string(),
        Ok(Ok(_)) => "ok".to_string(),
        Ok(Err(error)) => format!("{}: {}", error.code.as_str(), error.message),
    }
}

/// Fifty callers at the same moment, and every different answer that they get.
async fn check_50(verifier: &Arc<TokenVerifier>, token: &str) -> Vec<String> {
    let mut callers = JoinSet::new();
    for _ in 0..50 {
        let (verifier, token) = (verifier.clone(), token.to_string());
        callers.spawn(async move { check(&verifier, &token, Audience::Staff).await });
    }
    let mut answers = callers.join_all().await;
    answers.sort();
    answers.dedup();
    answers
}

/// A private key of P-384 as PKCS #8, without its public point.
fn p384_key() -> EncodingKey {
    let start = "304e020100301006072a8648ce3d020106052b81040022043730350201010430";
    EncodingKey::from_ec_der(&[from_hex(start), vec![7; 48]].concat())
}
