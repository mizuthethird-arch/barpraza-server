//! Secrets in the details of an audit entry.

use kernel::redact::redact;
use serde_json::{Value, json};

// redact > replaces the value of %s
#[test]
fn redact_replaces_the_value_of() {
    let keys = [
        "password",
        "pin",
        "token",
        "code",
        "cookie",
        "authorization",
    ];
    for key in keys {
        assert_eq!(
            redact(&json!({ key: "secret-value" })),
            json!({ key: "[REDACTED]" }),
            "key {key}"
        );
    }
}

// redact > replaces the value of %s whatever its case or separator
#[test]
fn redact_replaces_the_value_of_whatever_its_case_or_separator() {
    let keys = [
        "refreshToken",
        "refresh_token",
        "Pin_Code",
        "session-cookie",
        "Authorization",
    ];
    for key in keys {
        assert_hidden(key);
    }
}

// redact > keeps keys that only contain a secret word inside another word
#[test]
fn redact_keeps_keys_that_only_contain_a_secret_word_inside_another_word() {
    let data = json!({ "pinned": "yes", "sessionId": "s1", "duration": "15m", "encoded": "x" });

    assert_eq!(redact(&data), data);
}

// redact > returns a new object and leaves the input alone
#[test]
fn redact_returns_a_new_object_and_leaves_the_input_alone() {
    let input = json!({ "token": "abc", "reason": "invalid_credentials" });
    let copy = input.clone();

    let output = redact(&input);

    assert_eq!(input, copy);
    assert_eq!(
        output,
        json!({ "token": "[REDACTED]", "reason": "invalid_credentials" })
    );
}

// x-api-key, x-forwarded-for and x-real-ip
#[test]
fn whole_secret_names_are_hidden() {
    let keys = [
        "x-api-key",
        "x-forwarded-for",
        "x-real-ip",
        "X-Api-Key",
        "X-Forwarded-For",
        "X-Real-IP",
        "x_real_ip",
    ];
    for key in keys {
        assert_hidden(key);
    }

    // Only the whole name is secret, not its parts.
    let data = json!({ "x-forwarded-proto": "https", "key": "k1", "real-ip-count": 2, "x-real-ip-count": 2 });
    assert_eq!(redact(&data), data);
}

// the words that the log lines hide are hidden here too
#[test]
fn every_other_secret_word_is_hidden() {
    let keys = [
        "csrf",
        "identity",
        "signature",
        "secret",
        "X-CSRF-Token",
        "x-bp-identity",
        "x-hub-signature-256",
        "clientSecret",
    ];
    for key in keys {
        assert_hidden(key);
    }
}

// names of secrets that the original list does not have
#[test]
fn names_of_keys_cards_and_codes_are_hidden() {
    let keys = [
        "api_key",
        "apiKey",
        "apikey",
        "stripe-api-key",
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
    ];
    for key in keys {
        assert_hidden(key);
    }

    let data = json!({
        "api": "v1",
        "key": "k1",
        "card": "visa",
        "number": 7,
        "session": "s1",
        "footprint": 2,
    });
    assert_eq!(redact(&data), data);
}

// here the word `code` is enough, and its value can be a number
#[test]
fn every_name_with_the_word_code_is_hidden() {
    for key in ["resetCode", "verification_code", "code_hash"] {
        assert_hidden(key);
    }
    assert_eq!(
        redact(&json!({ "code": 123_456 })),
        json!({ "code": "[REDACTED]" })
    );
}

// digits at the end belong to the word, and capitals can be a word
#[test]
fn digits_and_capitals_do_not_hide_a_secret_word() {
    for key in [
        "password2",
        "pin1",
        "newPassword2",
        "PINHash",
        "userPINHash",
    ] {
        assert_hidden(key);
    }
}

// a new word starts after -, _, a dot, a space and at a change of case
#[test]
fn a_key_is_split_at_every_separator() {
    let keys = [
        "my pin",
        "my-pin",
        "my_pin",
        "my.pin",
        "myPin",
        "step2Pin",
        "MY_PIN",
        "user.password",
        "user[password]",
        "payment.card.token",
    ];
    for key in keys {
        assert_hidden(key);
    }

    let data = json!({
        "shipping": "a",
        "Tokens": "b",
        "PINNED": "c",
        "secretary": "d",
        "user.name": "e",
        "tokens.count": 2,
    });
    assert_eq!(redact(&data), data);
}

// objects and lists, at any depth
#[test]
fn redact_walks_objects_and_lists() {
    let input = json!({
        "user": { "name": "Ana", "login": { "password": "secret-value" } },
        "devices": [{ "id": 1, "pin": "secret-value" }, [{ "token": "secret-value" }]],
        "tags": ["terrace", "lunch"],
        "count": 0,
        "paid": false,
        "table": null,
    });

    assert_eq!(
        redact(&input),
        json!({
            "user": { "name": "Ana", "login": { "password": "[REDACTED]" } },
            "devices": [{ "id": 1, "pin": "[REDACTED]" }, [{ "token": "[REDACTED]" }]],
            "tags": ["terrace", "lunch"],
            "count": 0,
            "paid": false,
            "table": null,
        })
    );
}

// a secret is not always a text, and a null is hidden here, unlike in a log line
#[test]
fn a_secret_of_any_type_is_replaced_whole() {
    let secrets = [
        json!(1234),
        json!(["a", "b"]),
        json!({ "value": "a" }),
        json!(null),
    ];
    for secret in secrets {
        assert_eq!(
            redact(&json!({ "pin": secret })),
            json!({ "pin": "[REDACTED]" }),
            "secret {secret}"
        );
    }
}

/// Checks that the value of `key` is replaced.
fn assert_hidden(key: &str) {
    let output: Value = redact(&json!({ key: "secret-value" }));
    assert_eq!(output, json!({ key: "[REDACTED]" }), "key {key}");
}
