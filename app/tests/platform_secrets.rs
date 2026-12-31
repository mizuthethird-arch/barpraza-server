//! The generator of the secrets: secret files, users of MySQL and settings of a new machine.
//! Each test runs it in a folder of its own and reads the files back.

use app::cli::secrets;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, crypto};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SQL_FILE: &str = "docker/mysql/01-databases.sql";
const SETTINGS_FILE: &str = "env/dev.env";
const SETTINGS_EXAMPLE: &str = "env/dev.env.example";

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

/// What stands before the private part and the public point of a P-256 key in PKCS #8.
const KEY_START: &str = "308187020100301306072a8648ce3d020106082a8648ce3d030107046d306b0201010420";
const POINT_START: &str = "a14403420004";

// MySQL secrets

#[test]
fn mysql_secrets_writes_the_root_password_and_one_different_migrator_password_per_database() {
    let machine = Machine::with_secrets("mysql_secrets");
    assert!(machine.secret("mysql_root_password").len() >= 24);

    let passwords = SCHEMAS.map(|schema| machine.migrator_password(schema));
    assert_eq!(number_of_different(&passwords), SCHEMAS.len());
    for schema in SCHEMAS {
        assert_ne!(
            machine.migrator_password(schema),
            machine.password(schema),
            "{schema}: both users have one password"
        );
    }
}

// mysql/init/01-databases.sql

#[test]
fn mysql_init_01_databases_sql_creates_one_database_per_service_that_has_one_and_none_for_gateway_or_realtime()
 {
    let sql = Machine::with_secrets("sql_databases").read(SQL_FILE);
    for schema in SCHEMAS {
        assert_contains(&sql, &format!("CREATE DATABASE IF NOT EXISTS `{schema}`;"));
    }
    assert!(!sql.contains("`gateway`"), "gateway has a database");
    assert!(!sql.contains("`realtime`"), "realtime has a database");
}

#[test]
fn mysql_init_01_databases_sql_creates_the_service_user_with_rows_only_and_its_migrator_with_all_each_on_its_own()
 {
    let machine = Machine::with_secrets("sql_users");
    let sql = machine.read(SQL_FILE);
    for schema in SCHEMAS {
        // fiscal may change and delete rows table by table only, and its migrator gives that right.
        let (rights, migrator_end) = match schema {
            "fiscal" => ("SELECT, INSERT, LOCK TABLES", " WITH GRANT OPTION"),
            _ => ("SELECT, INSERT, UPDATE, DELETE, LOCK TABLES", ""),
        };
        let own = machine.password(schema);
        let migrator = machine.migrator_password(schema);
        for statement in [
            format!("CREATE USER IF NOT EXISTS '{schema}'@'%' IDENTIFIED BY '{own}';"),
            format!("GRANT {rights} ON `{schema}`.* TO '{schema}'@'%';"),
            format!(
                "CREATE USER IF NOT EXISTS '{schema}_migrator'@'%' IDENTIFIED BY '{migrator}';"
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
    let sql = Machine::with_secrets("sql_all").read(SQL_FILE);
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
    assert_contains(&machine.read(SQL_FILE), "'ops'@'%' IDENTIFIED BY 'rotated'");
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
    assert!(kid.len() > 8, "the kid {kid} is short");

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
    assert_eq!(machine.only_key("jwt_public_keys"), expected);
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
        assert_eq!(value, value.trim_end(), "{name} ends with white space");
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
    let before = machine.secret("magic_link_code_pepper");
    machine.generate();
    assert_eq!(machine.password("catalog"), "mine");
    assert_eq!(machine.secret("jwt_active_kid"), "kid-mine");
    assert_eq!(machine.read(SETTINGS_FILE), "SERVICE_NAME=edited\n");
    assert_eq!(machine.secret("magic_link_code_pepper"), before);
}

#[test]
fn generatesecrets_adds_the_keys_an_existing_env_file_lacks_and_keeps_its_own_values() {
    let machine = Machine::new("missing_settings");
    machine.write(
        SETTINGS_EXAMPLE,
        "SERVICE_NAME=bp-catalog\n# Bucket\nS3_BUCKET=bp-media\n",
    );
    machine.write(SETTINGS_FILE, "SERVICE_NAME=mine");
    machine.generate();
    machine.generate();
    assert_eq!(
        machine.read(SETTINGS_FILE),
        "SERVICE_NAME=mine\nS3_BUCKET=bp-media\n"
    );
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
    // The binary takes the place of node: make secrets runs it in the workspace container.
    let machine = Machine::new("make_secrets");
    for path in ["Makefile", "compose.yaml", "scripts"] {
        copy(&repo_path(path), &machine.path(path));
    }
    let output = machine.make_with_stand_ins("secrets");
    assert!(
        output.status.success(),
        "make secrets ends with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout)
    );

    let calls = machine.read("calls.txt");
    let runs_the_generator = |call: &str| {
        let in_workspace = call.starts_with("docker compose") && call.contains(" workspace ");
        let names_the_server = call.contains("barpraza-server") || call.contains("-p app");
        in_workspace && names_the_server && call.ends_with(" secrets")
    };
    assert!(
        calls.lines().any(runs_the_generator),
        "make secrets does not run the server with the word secrets in the workspace:\n{calls}"
    );
    for call in calls.lines() {
        assert!(call.starts_with("docker "), "a program of the host: {call}");
        assert!(!call.contains("install"), "packages are installed: {call}");
    }
}

#[test]
fn scripts_secrets_sh_on_a_fresh_machine_works_because_the_generator_uses_node_built_ins_only() {
    // The binary needs no other program: it runs without PATH and any other variable.
    let machine = Machine::new("only_the_binary");
    let output = Command::new(env!("CARGO_BIN_EXE_barpraza-server"))
        .arg("secrets")
        .current_dir(&machine.root)
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .expect("the server starts");
    assert!(output.status.success(), "it ends with {}", output.status);
    for path in ["secrets/jwt_signing_keys.txt", SQL_FILE, SETTINGS_FILE] {
        assert!(machine.path(path).is_file(), "{path} is not written");
    }

    let printed = [output.stdout, output.stderr].concat();
    let printed = String::from_utf8_lossy(&printed);
    for name in machine.secret_names() {
        assert!(
            !printed.contains(&machine.secret(&name)),
            "{name} is printed"
        );
    }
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
        let mode = fs::metadata(machine.path(&file)).map(|data| data.permissions().mode() & 0o777);
        assert_eq!(mode.ok(), Some(0o600), "the mode of {file}");
        assert!(
            compose.contains(&format!("file: ./{file}\n")),
            "compose.yaml does not declare {name}"
        );
    }
}

// A new machine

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

    fn secret(&self, name: &str) -> String {
        self.read(&format!("secrets/{name}.txt"))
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

    /// Runs make with programs that only write down how they were called.
    fn make_with_stand_ins(&self, word: &str) -> Output {
        let script = "#!/bin/sh\necho \"$(basename \"$0\") $*\" >> \"$CALLS_FILE\"\n";
        for program in ["docker", "cargo", "node", "npm", "pnpm"] {
            let path = format!("stand-ins/{program}");
            self.write(&path, script);
            fs::set_permissions(self.path(&path), fs::Permissions::from_mode(0o755))
                .expect("the stand-in can be made executable");
        }
        self.write("calls.txt", "");
        let old_path = std::env::var("PATH").expect("PATH is set");
        let stand_ins = self.path("stand-ins");

        Command::new("make")
            .arg(word)
            .current_dir(&self.root)
            .env("PATH", format!("{}:{old_path}", stand_ins.display()))
            .env("CALLS_FILE", self.path("calls.txt"))
            // The test itself can be started by make, and that make hands down its options.
            .env_remove("MAKEFLAGS")
            .env_remove("MAKELEVEL")
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|error| panic!("make does not start: {error}"))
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

fn number_of_different<T: Ord>(values: &[T]) -> usize {
    values.iter().collect::<BTreeSet<_>>().len()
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
