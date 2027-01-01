//! The generator of the secrets: secret files, users of MySQL and settings of a new machine.
//! Each test runs it in a folder of its own and reads the files back.

use app::cli::secrets;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, crypto};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SQL_FILE: &str = "docker/mysql/01-databases.sql";
const SETTINGS_FILE: &str = "env/dev.env";
const SETTINGS_EXAMPLE: &str = "env/dev.env.example";

/// Stands in the SQL file before the generator refuses, and must stand there after it.
const OLD_SQL: &str = "-- as it was\n";

/// The 19 modules with a database, and bus.
const SCHEMAS: [&str; 20] = [
    "booking",
    "bus",
    "catalog",
    "channels",
    "content",
    "customers",
    "fiscal",
    "growth",
    "hardware",
    "identity",
    "intel",
    "inventory",
    "notify",
    "ops",
    "ordering",
    "payments",
    "procurement",
    "reports",
    "staffing",
    "venue",
];

/// The secrets of 32 random bytes that the original generator writes too.
const ORIGINAL_KEYS: [&str; 8] = [
    "magic_link_code_pepper",
    "gift_card_code_secret",
    "whatsapp_app_secret",
    "whatsapp_verify_token",
    "sms_auth_token",
    "channels_encryption_key",
    "mfa_secret_key",
    "print_token_kitchen",
];

/// The secrets that were a value in a settings file, or that are new.
/// The last three come from a provider; the mocks take a random value.
const NEW_KEYS: [&str; 6] = [
    "payments_sim_webhook_secret",
    "customer_phone_pepper",
    "recipient_hash_salt",
    "whatsapp_token",
    "content_instagram_token",
    "google_business_token",
];

/// The secrets with a form of their own. The two passwords of each schema come on top.
const OTHER_SECRETS: [&str; 7] = [
    "db_password_monitor",
    "jwt_active_kid",
    "jwt_public_keys",
    "jwt_signing_keys",
    "mysql_root_password",
    "vapid_private_key",
    "vapid_public_key",
];

/// What stands before the private part and the public point of a P-256 key in PKCS #8.
const KEY_START: &str = "308187020100301306072a8648ce3d020106082a8648ce3d030107046d306b0201010420";
const POINT_START: &str = "a14403420004";

/// The calls of `make secrets`. 1234 and 5678 are the user and the group of the stand-in for id.
/// Only the second call sees the real folders: no build script runs beside the secrets.
const SECRETS_CALLS: [&str; 2] = [
    "docker compose run --rm --user 1234:5678 workspace \
     cargo build --locked -p app --bin barpraza-server",
    "docker compose run --rm --user 1234:5678 --volume ./secrets:/workspace/secrets \
     --volume ./docker/mysql:/workspace/docker/mysql workspace \
     target/debug/barpraza-server secrets",
];

/// What `make up only=infra` calls after the calls of `make secrets`.
const INFRA_CALLS: [&str; 2] = [
    "docker compose up -d --wait caddy mysql seaweedfs mailpit lgtm",
    "docker compose run --rm seaweedfs-init",
];

const DOWN_CALLS: [&str; 1] = ["docker compose --profile tools down"];

/// For `Machine::make`: every call of docker works.
const NO_CALL: usize = 0;

/// Writes down how it was called, with each variable COMPOSE_ before the call: a script sets none.
/// The call with the number FAILING_CALL says so and ends with 7.
const STAND_IN: &str = r#"#!/bin/sh
echo "$(env | grep '^COMPOSE_' | tr '\n' ' ')$(basename "$0") $*" >> "$CALLS_FILE"
if [ "$(wc -l < "$CALLS_FILE")" -eq "$FAILING_CALL" ]; then
    echo "the stand-in fails" >&2
    exit 7
fi
"#;

/// A user that is never the real one, so a fixed number in a script is noticed.
const STAND_IN_ID: &str = r#"#!/bin/sh
case "$1" in
    -u) echo 1234 ;;
    -g) echo 5678 ;;
esac
"#;

// MySQL secrets

#[test]
fn mysql_secrets_writes_the_root_password_and_one_different_migrator_password_per_database() {
    let machine = Machine::with_secrets("mysql_secrets");
    assert!(machine.secret("mysql_root_password").len() >= 24);

    let passwords = SCHEMAS.map(|schema| machine.migrator_password(schema));
    assert_eq!(number_of_different(&passwords), SCHEMAS.len());
    for schema in SCHEMAS {
        assert!(
            machine.migrator_password(schema) != machine.password(schema),
            "{schema}: both users have one password"
        );
    }
}

// mysql/init/01-databases.sql

#[test]
fn mysql_init_01_databases_sql_creates_one_database_per_service_that_has_one_and_none_for_gateway_or_realtime()
 {
    let sql = Machine::with_secrets("sql_databases").sql();
    for schema in SCHEMAS {
        assert_contains(&sql, &format!("CREATE DATABASE IF NOT EXISTS `{schema}`;"));
    }
    assert!(!sql.contains("`gateway`"), "gateway has a database");
    assert!(!sql.contains("`realtime`"), "realtime has a database");
}

#[test]
fn mysql_init_01_databases_sql_creates_the_service_user_with_rows_only_and_its_migrator_with_all_each_on_its_own()
 {
    let sql = Machine::with_secrets("sql_users").sql();
    for schema in SCHEMAS {
        // fiscal may change and delete rows table by table only, and its migrator gives that right.
        let (rights, migrator_end) = match schema {
            "fiscal" => ("SELECT, INSERT, LOCK TABLES", " WITH GRANT OPTION"),
            _ => ("SELECT, INSERT, UPDATE, DELETE, LOCK TABLES", ""),
        };
        for statement in [
            format!(
                "CREATE USER IF NOT EXISTS '{schema}'@'%' IDENTIFIED BY '<db_password_{schema}>';"
            ),
            format!("GRANT {rights} ON `{schema}`.* TO '{schema}'@'%';"),
            format!(
                "CREATE USER IF NOT EXISTS '{schema}_migrator'@'%' \
                 IDENTIFIED BY '<db_migrator_password_{schema}>';"
            ),
            format!("GRANT ALL ON `{schema}`.* TO '{schema}_migrator'@'%'{migrator_end};"),
        ] {
            assert_contains(&sql, &statement);
        }

        let grants = sql.matches(&format!(" TO '{schema}'@'%'")).count();
        assert_eq!(grants, 1, "{schema}: the grants of the user of the module");
    }
}

#[test]
fn mysql_init_01_databases_sql_never_grants_all_on_every_database() {
    let sql = Machine::with_secrets("sql_all").sql();
    for statement in sql.split(';') {
        assert!(
            !(statement.contains("GRANT ALL") && statement.contains("ON *.*")),
            "ALL on every database:{statement}"
        );
    }
}

#[test]
fn mysql_init_01_databases_sql_is_rewritten_from_the_current_secrets_every_time() {
    let machine = Machine::with_secrets("sql_rewritten");
    machine.write("secrets/db_password_ops.txt", "rotated");
    machine.generate();
    let sql = machine.sql();
    assert_contains(&sql, "'ops'@'%' IDENTIFIED BY '<db_password_ops>'");
}

#[test]
fn otel_monitor_reads_the_state_of_mysql_and_nothing_else() {
    let sql = Machine::with_secrets("sql_monitor").sql();
    let statements: Vec<&str> = sql
        .split(';')
        .map(str::trim)
        .filter(|statement| statement.contains("otel_monitor"))
        .collect();
    let expected = [
        "CREATE USER IF NOT EXISTS 'otel_monitor'@'%' IDENTIFIED BY '<db_password_monitor>'",
        "GRANT PROCESS, REPLICATION CLIENT ON *.* TO 'otel_monitor'@'%'",
        "GRANT SELECT ON performance_schema.* TO 'otel_monitor'@'%'",
    ];
    assert_eq!(statements, expected);
}

// generateSecrets

#[test]
fn generatesecrets_lists_the_21_services() {
    assert_eq!(secrets::MODULES.len(), 21);
    assert_eq!(number_of_different(secrets::MODULES), 21);
    let found: BTreeSet<&str> = secrets::SCHEMAS.iter().copied().collect();
    assert_eq!(found, BTreeSet::from(SCHEMAS));
    assert!(!found.contains("gateway"));
    assert!(!found.contains("realtime"));
}

#[test]
fn generatesecrets_writes_an_ec_p_256_jwk_set_for_jwt_signing_keys_and_the_active_kid() {
    let machine = Machine::with_secrets("signing_keys");
    let kid = machine.secret("jwt_active_kid");
    assert!(kid.len() > 8, "the kid is short");

    let jwk = machine.only_key("jwt_signing_keys");
    let expected = [
        ("kty", "EC"),
        ("crv", "P-256"),
        ("kid", kid.as_str()),
        ("use", "sig"),
        ("alg", "ES256"),
    ];
    for (name, value) in expected {
        assert_eq!(jwk[name], value, "{name} of the signing key");
    }

    let message = b"hello";
    let signature =
        crypto::sign(message, &private_key(&jwk), Algorithm::ES256).expect("the private key signs");
    let public_key = DecodingKey::from_ec_components(text(&jwk, "x"), text(&jwk, "y"))
        .expect("x and y are a public key");
    let is_valid = crypto::verify(&signature, message, &public_key, Algorithm::ES256);
    assert!(is_valid.expect("the signature can be checked"));
}

#[test]
fn generatesecrets_writes_the_public_half_of_the_signing_keys_for_the_gateway() {
    let machine = Machine::with_secrets("public_keys");
    let mut expected = machine.only_key("jwt_signing_keys");
    let private_part = expected.as_object_mut().and_then(|key| key.remove("d"));
    assert!(
        private_part.is_some(),
        "the signing key has no private part"
    );
    assert!(
        machine.only_key("jwt_public_keys") == expected,
        "the public key is not the signing key without its private part"
    );
}

#[test]
fn generatesecrets_writes_32_byte_magic_link_code_pepper_gateway_internal_key_the_client_secrets_and_the_kitchen()
 {
    let machine = Machine::with_secrets("original_keys");
    for name in ORIGINAL_KEYS {
        assert_eq!(machine.bytes(name).len(), 32, "{name}");
    }
    // One server has no key between services.
    for name in machine.secret_names() {
        assert!(
            name != "gateway_internal_key" && !name.starts_with("service_client_secret_"),
            "{name} is still written"
        );
    }
}

#[test]
fn generatesecrets_writes_vapid_keys_65_byte_public_point_and_32_byte_private_scalar() {
    let machine = Machine::with_secrets("vapid");
    let public_key = machine.bytes("vapid_public_key");
    assert_eq!(public_key.len(), 65);
    assert_eq!(public_key[0], 4);
    assert_eq!(machine.bytes("vapid_private_key").len(), 32);
}

#[test]
fn generatesecrets_writes_one_different_db_password_per_service_that_has_a_database() {
    let machine = Machine::with_secrets("db_passwords");
    let passwords = SCHEMAS.map(|schema| machine.password(schema));
    assert_eq!(number_of_different(&passwords), SCHEMAS.len());
    for (schema, password) in SCHEMAS.iter().zip(&passwords) {
        assert!(password.len() >= 24, "{schema}: the password is short");
    }
    assert!(!machine.path("secrets/db_password_gateway.txt").exists());
}

#[test]
fn generatesecrets_writes_secret_files_without_a_trailing_newline() {
    let machine = Machine::with_secrets("no_newline");
    let names = machine.secret_names();
    assert!(names.contains("magic_link_code_pepper"));
    for name in names {
        let value = machine.secret(&name);
        assert!(value == value.trim_end(), "{name} ends with white space");
    }
}

#[test]
fn generatesecrets_creates_env_service_env_from_each_example() {
    let machine = Machine::with_secrets("settings");
    assert_eq!(machine.read(SETTINGS_FILE), "SERVICE_NAME=bp-server\n");
}

#[test]
fn generatesecrets_never_overwrites_an_existing_secret_or_env_file() {
    let machine = Machine::new("no_overwrite");
    machine.write("secrets/db_password_catalog.txt", "mine");
    machine.write("secrets/jwt_active_kid.txt", "kid-mine");
    machine.write(SETTINGS_FILE, "SERVICE_NAME=edited\n");
    machine.generate();
    let before = machine.files();
    machine.generate();
    assert!(machine.password("catalog") == "mine");
    assert!(machine.secret("jwt_active_kid") == "kid-mine");
    assert_eq!(machine.read(SETTINGS_FILE), "SERVICE_NAME=edited\n");
    assert_no_faults(&changes(&before, &machine.files()));
}

#[test]
fn generatesecrets_adds_the_keys_an_existing_env_file_lacks_and_keeps_its_own_values() {
    let machine = Machine::new("missing_settings");
    machine.write(
        SETTINGS_EXAMPLE,
        "SERVICE_NAME=bp-catalog\n# Bucket=one of four\nS3_BUCKET=bp-media\n",
    );
    for old in ["SERVICE_NAME=mine", "SERVICE_NAME=mine\n"] {
        machine.write(SETTINGS_FILE, old);
        machine.generate();
        machine.generate();
        assert_eq!(
            machine.read(SETTINGS_FILE),
            "SERVICE_NAME=mine\nS3_BUCKET=bp-media\n",
            "from {old:?}"
        );
    }
}

#[test]
fn generatesecrets_fails_when_an_env_example_is_missing() {
    let machine = Machine::new("no_example");
    fs::remove_file(machine.path(SETTINGS_EXAMPLE)).expect("the example can be removed");
    let error = secrets::generate_secrets(&machine.root).expect_err("there is no example");
    assert_contains(&error, SETTINGS_EXAMPLE);
}

// scripts/secrets.sh on a fresh machine

#[test]
fn scripts_secrets_sh_on_a_fresh_machine_runs_the_generator_with_plain_node_without_installing_packages_first()
 {
    // The binary takes the place of node: make secrets builds and runs it in the workspace container.
    let machine = Machine::with_make("make_secrets");
    let output = machine.make(&["secrets"], NO_CALL);
    assert!(output.status.success(), "it ends with {}", output.status);
    // A program of the host, as cargo or npm, would be a call too.
    assert_eq!(machine.calls(), SECRETS_CALLS);
}

#[test]
fn scripts_secrets_sh_on_a_fresh_machine_works_because_the_generator_uses_node_built_ins_only() {
    // The binary needs no other program: it runs without PATH and any other variable.
    let machine = Machine::new("only_the_binary");
    let output = machine.run_program();
    assert!(output.status.success(), "it ends with {}", output.status);
    assert!(
        !machine.shows_a_secret(&printed(&output)),
        "the program prints a secret"
    );

    let passwords = SCHEMAS.iter().flat_map(|schema| {
        ["db_password", "db_migrator_password"].map(|kind| format!("{kind}_{schema}"))
    });
    let keys = ORIGINAL_KEYS.iter().chain(&NEW_KEYS).chain(&OTHER_SECRETS);
    let expected: BTreeSet<String> = keys
        .map(|name| name.to_string())
        .chain(passwords)
        .map(|name| format!("secrets/{name}.txt"))
        .chain([SQL_FILE, SETTINGS_FILE, SETTINGS_EXAMPLE].map(String::from))
        .collect();
    let mut found: BTreeSet<String> = machine.files().into_keys().collect();
    found.retain(|path| machine.path(path).is_file());
    let differences: Vec<&String> = found.symmetric_difference(&expected).collect();
    assert!(
        differences.is_empty(),
        "written by mistake or missing: {differences:?}"
    );
}

// New

#[test]
fn every_signing_secret_is_made() {
    let machine = Machine::with_secrets("every_secret");
    let keys: Vec<Vec<u8>> = ORIGINAL_KEYS
        .iter()
        .chain(&NEW_KEYS)
        .map(|name| {
            let bytes = machine.bytes(name);
            assert_eq!(bytes.len(), 32, "{name}");
            bytes
        })
        .collect();
    assert_eq!(number_of_different(&keys), keys.len(), "two keys are equal");

    let compose = fs::read_to_string(repo_path("compose.yaml")).expect("compose.yaml can be read");
    for name in machine.secret_names() {
        let file = format!("secrets/{name}.txt");
        assert_eq!(machine.mode(&file), 0o600, "the mode of {file}");
        assert!(
            compose.contains(&format!("file: ./{file}\n")),
            "compose.yaml does not declare {name}"
        );
    }
}

// No half secrets

#[test]
fn an_empty_secret_file_is_an_error() {
    let machine = Machine::with_secrets("empty");
    let mut faults = Vec::new();
    for name in machine.secret_names() {
        let old = machine.secret(&name);
        machine.write_secret(&name, "");
        faults.extend(machine.fault("empty", &[&name]));
        machine.write_secret(&name, &old);
    }
    assert_no_faults(&faults);
}

#[test]
fn a_password_with_a_quote_a_backslash_or_a_control_character_is_an_error() {
    let machine = Machine::with_secrets("bad_password");
    let names = [
        "mysql_root_password",
        "db_password_monitor",
        "db_password_ops",
        "db_migrator_password_ops",
    ];
    let mut faults = Vec::new();
    for name in names {
        let old = machine.secret(name);
        for sign in ['\'', '\\', '\n', '\r', '\t', '\0', '\u{7f}', '\u{85}'] {
            for text in [
                format!("planted{sign}password"),
                format!("planted-password{sign}"),
            ] {
                machine.write_secret(name, &text);
                faults.extend(machine.fault(&format!("with {sign:?}"), &[name]));
            }
        }
        machine.write_secret(name, &old);
    }
    assert_no_faults(&faults);
}

#[test]
fn an_active_kid_that_is_not_in_the_signing_keys_is_an_error() {
    let machine = Machine::with_secrets("wrong_kid");
    let key = machine.only_key("jwt_signing_keys");
    let mut faults = Vec::new();
    // The second one stands in the file of the keys, but it is not a kid.
    for kid in ["planted-kid", text(&key, "x")] {
        machine.write_secret("jwt_active_kid", kid);
        let names = ["jwt_active_kid", "jwt_signing_keys"];
        faults.extend(machine.fault("an unknown kid", &names));
    }
    assert_no_faults(&faults);
}

#[test]
fn signing_keys_without_a_key_or_with_half_a_json_are_an_error() {
    let machine = Machine::with_secrets("no_signing_key");
    let mut faults = Vec::new();
    for keys in [
        r#"{"keys":[]}"#,
        r#"{"keys":"planted"}"#,
        r#"{"keys":[{"d":"planted"#,
        "{}",
        "planted",
    ] {
        machine.write_secret("jwt_signing_keys", keys);
        faults.extend(machine.fault(keys, &["jwt_signing_keys"]));
    }
    assert_no_faults(&faults);
}

#[test]
fn a_private_part_that_does_not_fit_its_signing_key_is_an_error() {
    let machine = Machine::with_secrets("wrong_private_part");
    let other = Machine::with_secrets("other_private_part");
    let machines = [&machine, &other];
    let public_keys = machines.map(|machine| machine.only_key("jwt_public_keys"));
    machine.write_secret("jwt_public_keys", &key_set(&public_keys.each_ref()));
    let keys = machines.map(|machine| machine.only_key("jwt_signing_keys"));

    let mut faults = Vec::new();
    for broken in [0, 1] {
        let foreign = keys[1 - broken]["d"].clone();
        for (what, private_part) in [
            ("missing", None),
            ("empty", Some(json!(""))),
            ("of another pair", Some(foreign)),
        ] {
            let mut keys = keys.clone();
            let members = keys[broken].as_object_mut().expect("a key is an object");
            members.remove("d");
            members.extend(private_part.map(|value| ("d".to_string(), value)));
            machine.write_secret("jwt_signing_keys", &key_set(&keys.each_ref()));
            let what = format!("key {broken} with a private part that is {what}");
            faults.extend(machine.fault(&what, &["jwt_signing_keys"]));
        }
    }
    assert_no_faults(&faults);
}

#[test]
fn a_signing_key_with_one_wrong_coordinate_is_an_error() {
    let machine = Machine::with_secrets("wrong_coordinate");
    let own = machine.only_key("jwt_signing_keys");
    let foreign = Machine::with_secrets("foreign_coordinate").only_key("jwt_signing_keys");
    let mut faults = Vec::new();
    for coordinate in ["x", "y"] {
        let mut key = own.clone();
        key[coordinate] = foreign[coordinate].clone();
        machine.write_secret("jwt_signing_keys", &key_set(&[&key]));
        // The public keys agree with the wrong key, so only its `d` shows the fault.
        key.as_object_mut().expect("a key is an object").remove("d");
        machine.write_secret("jwt_public_keys", &key_set(&[&key]));
        let what = format!("with a foreign {coordinate}");
        faults.extend(machine.fault(&what, &["jwt_signing_keys"]));
    }
    assert_no_faults(&faults);
}

#[test]
fn public_keys_that_do_not_fit_the_signing_keys_are_an_error() {
    let machine = Machine::with_secrets("wrong_public_keys");
    let own = machine.only_key("jwt_public_keys");
    let mut foreign = Machine::with_secrets("foreign_keys").only_key("jwt_public_keys");
    foreign["kid"] = own["kid"].clone();
    let mut with_foreign_y = own.clone();
    with_foreign_y["y"] = foreign["y"].clone();
    let with_private_part = machine.only_key("jwt_signing_keys");

    let mut faults = Vec::new();
    for (what, keys) in [
        ("another key with the same kid", key_set(&[&foreign])),
        ("a foreign y", key_set(&[&with_foreign_y])),
        ("one key too many", key_set(&[&own, &foreign])),
        ("no key", key_set(&[])),
        ("the private part", key_set(&[&with_private_part])),
        ("half a JSON", r#"{"keys":[{"x":"planted"#.to_string()),
    ] {
        machine.write_secret("jwt_public_keys", &keys);
        let names = ["jwt_public_keys", "jwt_signing_keys"];
        faults.extend(machine.fault(what, &names));
    }
    assert_no_faults(&faults);
}

#[test]
fn vapid_keys_that_are_no_pair_are_an_error() {
    let machine = Machine::with_secrets("wrong_vapid");
    let foreign = Machine::with_secrets("foreign_vapid");
    let mut faults = Vec::new();
    for names in [
        ["vapid_private_key", "vapid_public_key"],
        ["vapid_public_key", "vapid_private_key"],
    ] {
        let name = names[0];
        let old = machine.secret(name);
        for (what, key) in [
            ("of another pair", foreign.secret(name)),
            ("that is no key", "planted".to_string()),
        ] {
            machine.write_secret(name, &key);
            faults.extend(machine.fault(what, &names));
        }
        machine.write_secret(name, &old);
    }
    assert_no_faults(&faults);
}

#[test]
fn a_vapid_private_key_that_is_no_key_gets_no_public_key() {
    let machine = Machine::with_secrets("no_vapid_key");
    let public_file = machine.path("secrets/vapid_public_key.txt");
    fs::remove_file(&public_file).expect("the public key can be removed");
    machine.write_secret("vapid_private_key", "planted");
    let fault = machine.fault("that is no key", &["vapid_private_key"]);
    assert_eq!(fault, None);
    assert!(!public_file.exists(), "a public key is written");
}

#[test]
fn a_public_key_whose_private_key_is_lost_is_an_error() {
    let mut faults = Vec::new();
    for (private, public) in [
        ("jwt_signing_keys", "jwt_public_keys"),
        ("vapid_private_key", "vapid_public_key"),
    ] {
        let machine = Machine::with_secrets(&format!("lost_{private}"));
        let file = machine.path(&format!("secrets/{private}.txt"));
        fs::remove_file(file).expect("the key can be removed");
        faults.extend(machine.fault("without its private key", &[private, public]));
    }
    assert_no_faults(&faults);
}

#[test]
fn a_link_to_nowhere_and_broken_bytes_are_an_error() {
    let mut faults = Vec::new();
    for name in ["db_password_ops", "sms_auth_token", "jwt_active_kid"] {
        let machine = Machine::with_secrets(&format!("link_{name}"));
        let file = machine.path(&format!("secrets/{name}.txt"));
        fs::remove_file(&file).expect("the secret can be removed");
        symlink("../outside.txt", &file).expect("the link can be made");
        faults.extend(machine.fault("a link to nowhere", &[name]));
        let is_written = machine.path("outside.txt").exists();
        assert!(!is_written, "{name} is written outside of secrets/");

        fs::remove_file(&file).expect("the link can be removed");
        fs::write(&file, b"planted\xff").expect("the bytes can be written");
        faults.extend(machine.fault("broken bytes", &[name]));
    }
    assert_no_faults(&faults);
}

#[test]
fn a_link_in_place_of_a_folder_with_secrets_is_an_error() {
    let paths = [
        "secrets",
        "docker",
        "docker/mysql",
        SQL_FILE,
        "env",
        SETTINGS_FILE,
    ];
    let mut faults = Vec::new();
    for path in paths {
        for target in ["outside", "nowhere"] {
            let case = format!("{path} leads to {target}");
            let machine = Machine::new(&format!("link_{}_{target}", path.replace('/', "_")));
            // Most secrets and one setting are missing, and the folders are open:
            // a generator that goes on changes something.
            machine.write_secret("db_password_ops", "mine");
            machine.write(SQL_FILE, OLD_SQL);
            machine.write(SETTINGS_FILE, "OTHER_NAME=mine\n");
            machine.set_mode("secrets", 0o755);
            machine.set_mode("docker/mysql", 0o755);

            let link = machine.path(path);
            fs::rename(&link, machine.path("outside")).expect("the original can be moved");
            let before = machine.files();
            symlink(machine.path(target), &link).expect("the link can be made");

            let output = machine.run_program();
            if output.status.code() != Some(1) {
                faults.push(format!("{case}: it ends with {}", output.status));
            }
            if !printed(&output).contains(&format!("{path} is a link")) {
                faults.push(format!("{case}: the error does not say that it is a link"));
            }
            if !link.is_symlink() {
                faults.push(format!("{case}: the link is replaced"));
            }
            // Without the link, everything must be as it was before the link.
            fs::remove_file(&link).expect("the link can be removed");
            let changed = changes(&before, &machine.files());
            if let Some(first) = changed.first() {
                faults.push(format!("{case}: {} changes, first: {first}", changed.len()));
            }
        }
    }
    assert_no_faults(&faults);
}

#[test]
fn a_wrong_secret_on_a_new_machine_leaves_no_sql_and_no_settings() {
    let machine = Machine::new("wrong_from_the_start");
    machine.write_secret("db_password_venue", "");
    assert!(secrets::generate_secrets(&machine.root).is_err());
    for file in [SQL_FILE, SETTINGS_FILE] {
        assert!(!machine.path(file).exists(), "{file} is written");
    }
}

#[test]
fn the_program_ends_with_1_and_names_the_file_of_a_wrong_secret() {
    let machine = Machine::with_secrets("program_refuses");
    machine.write_secret("db_password_ops", "planted-password\n");
    machine.write(SQL_FILE, OLD_SQL);
    let output = machine.run_program();
    assert_eq!(output.status.code(), Some(1));
    let fault = machine.fault_of(&printed(&output), &["db_password_ops"]);
    assert_eq!(fault, None);
}

// What the generator accepts

#[test]
fn two_signing_keys_in_another_spacing_are_accepted_when_the_second_one_is_active() {
    let machine = Machine::with_secrets("two_keys");
    let other = Machine::with_secrets("two_keys_other");
    for name in ["jwt_signing_keys", "jwt_public_keys"] {
        let keys = json!({ "keys": [other.only_key(name), machine.only_key(name)] });
        machine.write_secret(name, &format!("{keys:#}"));
    }
    machine.generate();
}

#[test]
fn the_folders_with_secrets_are_open_to_their_owner_only() {
    let machine = Machine::with_secrets("folder_modes");
    for folder in ["secrets", "docker/mysql"] {
        assert_eq!(machine.mode(folder), 0o700, "{folder} on a new machine");
        machine.set_mode(folder, 0o755);
    }
    machine.generate();
    for folder in ["secrets", "docker/mysql"] {
        assert_eq!(machine.mode(folder), 0o700, "{folder} that was open");
    }
}

#[test]
fn the_user_of_mysql_can_read_the_sql() {
    // It is another user than the owner. The folder keeps everybody else of the machine out.
    let machine = Machine::with_secrets("sql_mode");
    assert_eq!(machine.mode(SQL_FILE), 0o644, "on a new machine");
    machine.set_mode(SQL_FILE, 0o600);
    machine.generate();
    assert_eq!(machine.mode(SQL_FILE), 0o644, "of a file that was closed");
}

#[test]
fn an_old_secret_file_keeps_its_mode_and_its_content() {
    let machine = Machine::with_secrets("old_files");
    let names = machine.secret_names();
    let before: Vec<String> = names.iter().map(|name| machine.secret(name)).collect();
    machine.generate();
    for (name, old) in names.iter().zip(before) {
        assert!(machine.secret(name) == old, "{name} differs");
        let mode = machine.mode(&format!("secrets/{name}.txt"));
        assert_eq!(mode, 0o600, "the mode of {name}");
    }
}

// make secrets, make up and make down, with a stand-in for docker

#[test]
fn make_up_only_infra_makes_the_secrets_then_starts_five_services_then_makes_the_buckets() {
    let machine = Machine::with_make("make_up_infra");
    let output = machine.make(&["up", "only=infra"], NO_CALL);
    assert!(output.status.success(), "it ends with {}", output.status);
    assert_eq!(machine.calls(), up_calls());
}

#[test]
fn make_secrets_make_up_and_make_down_stop_at_the_first_call_that_fails() {
    let machine = Machine::with_make("make_stops");
    let cases: [(&[&str], Vec<&str>); 3] = [
        (&["secrets"], SECRETS_CALLS.to_vec()),
        (&["up", "only=infra"], up_calls()),
        (&["down"], DOWN_CALLS.to_vec()),
    ];
    for (words, calls) in cases {
        for failing in 1..=calls.len() {
            let output = machine.make(words, failing);
            let code = output.status.code();
            assert_eq!(code, Some(2), "make {words:?}, call {failing} fails");
            assert_eq!(machine.calls(), calls[..failing], "make {words:?}");
            assert_contains(&printed(&output), "the stand-in fails");
        }
    }
}

#[test]
fn make_up_without_infra_says_what_to_type_and_does_nothing() {
    let machine = Machine::with_make("make_up_refused");
    let before = machine.files();
    // The words of make, and what the sentence names beside `make up only=infra`.
    let cases: [(&[&str], &str); 6] = [
        (&["up"], "T030"),
        (&["up", "only="], "T030"),
        (&["up", "only=wrong"], "wrong"),
        (&["up", "only=infrastructure"], "infrastructure"),
        (&["up", "only=infra caddy"], "infra caddy"),
        (&["up", "only=INFRA"], "INFRA"),
    ];
    for (words, named) in cases {
        let output = machine.make(words, NO_CALL);
        assert_eq!(output.status.code(), Some(2), "the end of make {words:?}");
        let printed = printed(&output);
        assert_contains(&printed, "make up only=infra");
        assert_contains(&printed, named);
        assert!(machine.calls().is_empty(), "make {words:?} calls a program");
        assert_no_faults(&changes(&before, &machine.files()));
    }

    // make turns every error into 2. The script itself ends with 1.
    let output = machine.run("scripts/make/stack/up.sh", &[], NO_CALL);
    assert_eq!(output.status.code(), Some(1), "the end of up.sh");
}

#[test]
fn make_down_stops_the_stack_and_keeps_the_volumes() {
    let machine = Machine::with_make("make_down");
    let output = machine.make(&["down"], NO_CALL);
    assert!(output.status.success(), "it ends with {}", output.status);
    assert_eq!(machine.calls(), DOWN_CALLS);
}

#[test]
fn make_changes_no_file_and_prints_no_secret() {
    // The stand-in writes nothing, so each change comes from a script.
    let machine = Machine::with_make("make_keeps_files");
    machine.generate();
    let before = machine.files();
    let cases: [&[&str]; 3] = [&["secrets"], &["up", "only=infra"], &["down"]];
    for words in cases {
        let output = machine.make(words, NO_CALL);
        let faults = changes(&before, &machine.files());
        assert!(faults.is_empty(), "make {words:?}: {}", faults.join("\n"));
        let is_shown = machine.shows_a_secret(&printed(&output));
        assert!(!is_shown, "make {words:?} prints a secret");
    }
}

// A new machine

/// Mode and content of files and folders, by their paths.
type Files = BTreeMap<String, (u32, Vec<u8>)>;

/// A folder with the settings example and nothing else.
struct Machine {
    root: PathBuf,
}

impl Machine {
    /// Each test uses its own name, so the folders never meet.
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("secrets_{name}"));
        if root.exists() {
            fs::remove_dir_all(&root).expect("the old folder can be removed");
        }
        let machine = Self { root };
        machine.write(SETTINGS_EXAMPLE, "SERVICE_NAME=bp-server\n");
        machine
    }

    fn with_secrets(name: &str) -> Self {
        let machine = Self::new(name);
        machine.generate();
        machine
    }

    fn generate(&self) {
        secrets::generate_secrets(&self.root)
            .unwrap_or_else(|error| panic!("the secrets are not made: {error}"));
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.path(path))
            .unwrap_or_else(|error| panic!("{path} cannot be read: {error}"))
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.path(path);
        let folder = path.parent().expect("a file is in a folder");
        fs::create_dir_all(folder).expect("the folder can be created");
        fs::write(path, text).expect("the file can be written");
    }

    /// The SQL with the name of each password in place of it, as <db_password_ops>.
    /// So no message of a test shows a password.
    fn sql(&self) -> String {
        let mut sql = self.read(SQL_FILE);
        for name in self.secret_names() {
            sql = sql.replace(&self.secret(&name), &format!("<{name}>"));
        }
        sql
    }

    fn secret(&self, name: &str) -> String {
        self.read(&format!("secrets/{name}.txt"))
    }

    fn write_secret(&self, name: &str, value: &str) {
        self.write(&format!("secrets/{name}.txt"), value);
    }

    /// Runs the generator, which must refuse. Returns what is wrong with its answer.
    /// The error may name any file of `names`.
    fn fault(&self, what: &str, names: &[&str]) -> Option<String> {
        // Not the real SQL: the generator could write the same text again.
        self.write(SQL_FILE, OLD_SQL);
        let fault = match secrets::generate_secrets(&self.root) {
            Ok(()) => Some("it is accepted".to_string()),
            Err(error) => self.fault_of(&error, names),
        };
        fault.map(|fault| format!("{} {what}: {fault}", names[0]))
    }

    /// Never returns the error itself: it could hold a secret.
    fn fault_of(&self, error: &str, names: &[&str]) -> Option<String> {
        let is_named = |name: &&str| error.contains(&format!("secrets/{name}.txt"));
        if !names.iter().any(is_named) {
            return Some("the error does not name the file".to_string());
        }
        if error.contains("planted") || self.shows_a_secret(error) {
            return Some("the error holds a secret".to_string());
        }
        if self.read(SQL_FILE) != OLD_SQL {
            return Some("the SQL is changed".to_string());
        }
        None
    }

    /// Looks also for each long text inside a key set, as its private part.
    fn shows_a_secret(&self, printed: &str) -> bool {
        self.secret_names().iter().any(|name| {
            let bytes = fs::read(self.path(&format!("secrets/{name}.txt"))).unwrap_or_default();
            let value = String::from_utf8_lossy(&bytes);
            let mut parts = value.split('"').filter(|part| part.len() >= 10);
            parts.any(|part| printed.contains(part))
        })
    }

    /// Runs the server with the word secrets, without PATH and any other variable.
    /// Only the coverage may say where its profile goes: else it lands in the folder of the machine.
    fn run_program(&self) -> Output {
        Command::new(env!("CARGO_BIN_EXE_barpraza-server"))
            .arg("secrets")
            .current_dir(&self.root)
            .env_clear()
            .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|file| ("LLVM_PROFILE_FILE", file)))
            .stdin(Stdio::null())
            .output()
            .expect("the server starts")
    }

    fn password(&self, schema: &str) -> String {
        self.secret(&format!("db_password_{schema}"))
    }

    fn migrator_password(&self, schema: &str) -> String {
        self.secret(&format!("db_migrator_password_{schema}"))
    }

    fn bytes(&self, name: &str) -> Vec<u8> {
        decode(&self.secret(name))
    }

    /// The names of the files in secrets/, without .txt.
    fn secret_names(&self) -> BTreeSet<String> {
        let entries = fs::read_dir(self.path("secrets")).expect("secrets/ can be read");
        entries
            .map(|entry| {
                let file = entry.expect("the entry can be read").file_name();
                let file = file.to_string_lossy();
                file.strip_suffix(".txt").unwrap_or(&file).to_string()
            })
            .collect()
    }

    /// The key of a JWK set that has exactly one.
    fn only_key(&self, name: &str) -> Value {
        let set: Value = serde_json::from_str(&self.secret(name)).expect("the set is JSON");
        let keys = set["keys"].as_array().expect("the set has keys");
        assert_eq!(keys.len(), 1, "the number of keys in {name}");
        keys[0].clone()
    }

    /// A machine with the real Makefile and scripts, and stand-ins for the programs they call.
    fn with_make(name: &str) -> Self {
        let machine = Self::new(name);
        for path in ["Makefile", "compose.yaml", "scripts"] {
            copy(&repo_path(path), &machine.path(path));
        }
        for program in ["docker", "cargo", "node", "npm", "pnpm"] {
            machine.write_program(program, STAND_IN);
        }
        machine.write_program("id", STAND_IN_ID);
        machine.write("calls.txt", "");
        machine
    }

    fn write_program(&self, name: &str, script: &str) {
        let path = format!("stand-ins/{name}");
        self.write(&path, script);
        self.set_mode(&path, 0o755);
    }

    fn make(&self, words: &[&str], failing_call: usize) -> Output {
        self.run("make", words, failing_call)
    }

    /// Runs make or a script with the stand-ins. `failing_call` is the number of the call that fails.
    fn run(&self, program: &str, words: &[&str], failing_call: usize) -> Output {
        self.write("calls.txt", "");
        let old_path = std::env::var("PATH").expect("PATH is set");
        let stand_ins = self.path("stand-ins");

        let mut command = Command::new(program);
        // The test itself can be started by make, and that make hands down its options.
        for name in ["MAKEFLAGS", "GNUMAKEFLAGS", "MFLAGS", "MAKELEVEL", "only"] {
            command.env_remove(name);
        }
        // The stand-in writes them down, and here they are not from a script.
        for (name, _) in std::env::vars().filter(|(name, _)| name.starts_with("COMPOSE_")) {
            command.env_remove(name);
        }
        command
            .args(words)
            .current_dir(&self.root)
            .env("PATH", format!("{}:{old_path}", stand_ins.display()))
            .env("CALLS_FILE", self.path("calls.txt"))
            .env("FAILING_CALL", failing_call.to_string())
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|error| panic!("{program} does not start: {error}"))
    }

    /// The calls of the last make, in their order.
    fn calls(&self) -> Vec<String> {
        self.read("calls.txt").lines().map(String::from).collect()
    }

    /// All files and folders of the machine. The list of the calls is left out.
    fn files(&self) -> Files {
        let mut found = BTreeMap::new();
        let mut folders = vec![self.root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).expect("the folder can be read") {
                let path = entry.expect("the entry can be read").path();
                let name = path.strip_prefix(&self.root).expect("it is in the folder");
                let name = name.to_string_lossy().into_owned();
                let content = if path.is_dir() {
                    folders.push(path);
                    Vec::new()
                } else {
                    fs::read(path).expect("the file can be read")
                };
                found.insert(name.clone(), (self.mode(&name), content));
            }
        }
        found.remove("calls.txt");
        found
    }

    fn mode(&self, path: &str) -> u32 {
        let data = fs::metadata(self.path(path)).expect("the path exists");
        data.permissions().mode() & 0o777
    }

    fn set_mode(&self, path: &str, mode: u32) {
        fs::set_permissions(self.path(path), fs::Permissions::from_mode(mode))
            .expect("the mode can be set");
    }
}

// Keys

fn text<'a>(jwk: &'a Value, name: &str) -> &'a str {
    jwk[name]
        .as_str()
        .unwrap_or_else(|| panic!("the key has no {name}"))
}

fn decode(text: &str) -> Vec<u8> {
    URL_SAFE_NO_PAD
        .decode(text)
        .unwrap_or_else(|error| panic!("the value is not base64url: {error}"))
}

fn key_set(keys: &[&Value]) -> String {
    json!({ "keys": keys }).to_string()
}

/// jsonwebtoken takes a private key as PKCS #8, not as a JWK.
fn private_key(jwk: &Value) -> EncodingKey {
    let [d, x, y] = ["d", "x", "y"].map(|name| decode(text(jwk, name)));
    let der = [from_hex(KEY_START), d, from_hex(POINT_START), x, y].concat();
    EncodingKey::from_ec_der(&der)
}

fn from_hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|start| u8::from_str_radix(&text[start..start + 2], 16).expect("two hex digits"))
        .collect()
}

// Checks

/// All calls of `make up only=infra`.
fn up_calls() -> Vec<&'static str> {
    [SECRETS_CALLS, INFRA_CALLS].concat()
}

/// What a program printed, on both ways.
fn printed(output: &Output) -> String {
    let bytes = [output.stdout.as_slice(), &output.stderr].concat();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Names each file that is new, gone or changed. Never shows a content: it could be a secret.
fn changes(before: &Files, after: &Files) -> Vec<String> {
    let paths: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    paths
        .into_iter()
        .filter(|path| before.get(*path) != after.get(*path))
        .map(|path| format!("{path} is new, gone or changed"))
        .collect()
}

fn number_of_different<T: Ord>(values: &[T]) -> usize {
    values.iter().collect::<BTreeSet<_>>().len()
}

fn assert_no_faults(faults: &[String]) {
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

fn assert_contains(text: &str, part: &str) {
    assert!(text.contains(part), "{part} is missing in:\n{text}");
}

// Files

fn repo_path(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path)
}

/// Copies a file or a folder. A path that does not exist yet is left out.
fn copy(from: &Path, to: &Path) {
    if from.is_dir() {
        for entry in fs::read_dir(from).expect("the folder can be read") {
            let name = entry.expect("the entry can be read").file_name();
            copy(&from.join(&name), &to.join(&name));
        }
    } else if from.is_file() {
        let folder = to.parent().expect("a file is in a folder");
        fs::create_dir_all(folder).expect("the folder can be created");
        fs::copy(from, to).expect("the file can be copied");
    }
}
