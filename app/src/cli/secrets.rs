//! Makes the secret files, the users of MySQL and the settings file of a new machine.
//! Nothing here prints a secret: an error names a file, never its content.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::SecretKey;
use p256::elliptic_curve::Generate;
use p256::elliptic_curve::sec1::ToSec1Point;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs::{self, OpenOptions, Permissions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::ExitCode;

/// All modules of the server.
pub const MODULES: &[&str] = &[
    "booking",
    "catalog",
    "channels",
    "content",
    "customers",
    "fiscal",
    "gateway",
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
    "realtime",
    "reports",
    "staffing",
    "venue",
];

/// The modules with a database, and bus.
pub const SCHEMAS: &[&str] = &[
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

/// The keys and tokens of 32 random bytes. The last five come from a provider
/// (Twilio, Meta and Google); the mocks take a random value, and a real provider
/// needs its own value in that file.
const KEYS: [&str; 14] = [
    "magic_link_code_pepper",
    "mfa_secret_key",
    "gift_card_code_secret",
    "channels_encryption_key",
    "print_token_kitchen",
    "payments_sim_webhook_secret",
    "customer_phone_pepper",
    "recipient_hash_salt",
    "whatsapp_verify_token",
    "sms_auth_token",
    "whatsapp_app_secret",
    "whatsapp_token",
    "content_instagram_token",
    "google_business_token",
];

/// The members of a key that everyone may see. `d`, the private part, is not one of them.
const PUBLIC_MEMBERS: [&str; 7] = ["kty", "crv", "x", "y", "kid", "use", "alg"];

const SQL_FOLDER: &str = "docker/mysql";
const SQL_FILE: &str = "docker/mysql/01-databases.sql";
const SETTINGS_FILE: &str = "env/dev.env";
const SETTINGS_EXAMPLE: &str = "env/dev.env.example";

/// The word `secrets` of the server: makes everything below the current folder.
pub fn run() -> ExitCode {
    match generate_secrets(Path::new(".")) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("secrets: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Writes secrets/, docker/mysql/01-databases.sql and env/dev.env below `root`.
/// A secret that exists is never changed. A wrong one is an error, and then the SQL stays as it was.
pub fn generate_secrets(root: &Path) -> Result<(), String> {
    refuse_links(root)?;
    let folder = root.join("secrets");
    create_private_folder(&folder)?;

    write_signing_keys(&folder)?;
    write_vapid_keys(&folder)?;
    for name in KEYS {
        write_once(&folder, name, random_text::<32>)?;
    }
    write_databases_sql(root, &folder)?;
    write_settings(root)
}

/// Refuses a link on the way to a file: the text would land in another place.
fn refuse_links(root: &Path) -> Result<(), String> {
    for path in [
        "secrets",
        "docker",
        SQL_FOLDER,
        SQL_FILE,
        "env",
        SETTINGS_FILE,
    ] {
        if root.join(path).is_symlink() {
            return Err(format!("{path} is a link"));
        }
    }
    Ok(())
}

/// The content of secrets/<name>.txt. A missing file is made first, readable by its owner only.
fn write_once(
    folder: &Path,
    name: &str,
    make: impl FnOnce() -> Result<String, String>,
) -> Result<String, String> {
    let path = folder.join(format!("{name}.txt"));
    if path.exists() {
        let value = read_text(&path)?;
        if value.is_empty() {
            return Err(format!("secrets/{name}.txt is empty"));
        }
        return Ok(value);
    }
    let value = make()?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .and_then(|mut file| file.write_all(value.as_bytes()))
        .map_err(|error| failed(&path, error))?;
    Ok(value)
}

/// Random bytes of the operating system, as base64url.
fn random_text<const BYTES: usize>() -> Result<String, String> {
    let bytes = <[u8; BYTES]>::try_generate().map_err(no_random)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn new_key() -> Result<SecretKey, String> {
    SecretKey::try_generate().map_err(no_random)
}

/// The private key in a base64url text, if it is one.
fn read_key(text: &str) -> Option<SecretKey> {
    let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
    SecretKey::from_slice(&bytes).ok()
}

/// The public point of a key: the byte 4, then x and y of 32 bytes each.
fn public_point(key: &SecretKey) -> Vec<u8> {
    let not_compressed = false;
    key.public_key()
        .to_sec1_point(not_compressed)
        .as_bytes()
        .to_vec()
}

/// The keys that sign the tokens of identity, and their public half.
fn write_signing_keys(folder: &Path) -> Result<(), String> {
    let kid = write_once(folder, "jwt_active_kid", random_text::<12>)?;
    let signing_text = write_once(folder, "jwt_signing_keys", || signing_key_set(&kid))?;
    let signing_keys = read_signing_keys(&signing_text)?;
    if !signing_keys.iter().any(|key| key["kid"] == kid) {
        return Err("secrets/jwt_signing_keys.txt has no key with the kid of \
             secrets/jwt_active_kid.txt"
            .to_string());
    }

    let public_keys = public_key_set(&signing_keys);
    let public_text = write_once(folder, "jwt_public_keys", || Ok(public_keys.to_string()))?;
    // Compared as JSON: another spacing or order of the members is no fault.
    let found: Option<Value> = serde_json::from_str(&public_text).ok();
    if found != Some(public_keys) {
        return Err(
            "secrets/jwt_public_keys.txt does not fit secrets/jwt_signing_keys.txt".to_string(),
        );
    }
    Ok(())
}

/// A new JWK set with one ES256 key.
fn signing_key_set(kid: &str) -> Result<String, String> {
    let key = new_key()?;
    let (x, y) = public_x_and_y(&key);
    let jwk = json!({
        "kty": "EC",
        "crv": "P-256",
        "x": x,
        "y": y,
        "d": URL_SAFE_NO_PAD.encode(key.to_bytes()),
        "kid": kid,
        "use": "sig",
        "alg": "ES256",
    });
    Ok(json!({ "keys": [jwk] }).to_string())
}

/// The keys of a JWK set. Each one must have the private part of its public point.
fn read_signing_keys(text: &str) -> Result<Vec<Value>, String> {
    // The error of serde_json is left out: it can show a part of the key.
    let set: Value = serde_json::from_str(text)
        .map_err(|_| "secrets/jwt_signing_keys.txt is not JSON".to_string())?;
    let keys = set["keys"]
        .as_array()
        .ok_or("secrets/jwt_signing_keys.txt is not a key set")?;
    if !keys.iter().all(is_key_pair) {
        return Err(
            "secrets/jwt_signing_keys.txt has a key whose d does not fit its x and y".to_string(),
        );
    }
    Ok(keys.clone())
}

/// Whether the private part `d` of a JWK belongs to its `x` and `y`.
fn is_key_pair(jwk: &Value) -> bool {
    let Some(key) = jwk["d"].as_str().and_then(read_key) else {
        return false;
    };
    let (x, y) = public_x_and_y(&key);
    jwk["x"] == x && jwk["y"] == y
}

fn public_x_and_y(key: &SecretKey) -> (String, String) {
    let point = public_point(key);
    let (x, y) = point[1..].split_at(32);
    (URL_SAFE_NO_PAD.encode(x), URL_SAFE_NO_PAD.encode(y))
}

fn public_key_set(signing_keys: &[Value]) -> Value {
    let public_keys: Vec<Value> = signing_keys.iter().map(public_members).collect();
    json!({ "keys": public_keys })
}

fn public_members(key: &Value) -> Value {
    PUBLIC_MEMBERS
        .iter()
        .map(|name| (name.to_string(), key[*name].clone()))
        .collect()
}

/// The key pair of the browser push. The public key is made from the private one in the file,
/// so the two always belong together.
fn write_vapid_keys(folder: &Path) -> Result<(), String> {
    let private_key = write_once(folder, "vapid_private_key", || {
        Ok(URL_SAFE_NO_PAD.encode(new_key()?.to_bytes()))
    })?;
    let key = read_key(&private_key).ok_or("secrets/vapid_private_key.txt is not a P-256 key")?;
    let expected = URL_SAFE_NO_PAD.encode(public_point(&key));
    let public_key = write_once(folder, "vapid_public_key", || Ok(expected.clone()))?;
    if public_key != expected {
        return Err(
            "secrets/vapid_public_key.txt does not fit secrets/vapid_private_key.txt".to_string(),
        );
    }
    Ok(())
}

/// Makes the passwords and writes the SQL again, so it always holds the current ones.
/// The file is readable by the user of the MySQL container; its folder only by the owner.
fn write_databases_sql(root: &Path, secrets: &Path) -> Result<(), String> {
    password(secrets, "mysql_root_password")?;

    let mut sql = String::new();
    for schema in SCHEMAS {
        sql.push_str(&schema_sql(secrets, schema)?);
    }
    sql.push_str(&monitor_sql(secrets)?);

    let folder = root.join(SQL_FOLDER);
    create_private_folder(&folder)?;
    let file = root.join(SQL_FILE);
    fs::write(&file, sql).map_err(|error| failed(&file, error))?;
    set_mode(&file, 0o644)
}

/// The database of a module, its user and its migrator user.
fn schema_sql(secrets: &Path, schema: &str) -> Result<String, String> {
    let own_password = password(secrets, &format!("db_password_{schema}"))?;
    let migrator_password = password(secrets, &format!("db_migrator_password_{schema}"))?;
    // fiscal changes and deletes rows table by table only, and its migrator gives that right.
    let (rights, migrator_end) = if schema == "fiscal" {
        ("SELECT, INSERT, LOCK TABLES", " WITH GRANT OPTION")
    } else {
        ("SELECT, INSERT, UPDATE, DELETE, LOCK TABLES", "")
    };
    Ok(format!(
        "CREATE DATABASE IF NOT EXISTS `{schema}`;\n\
         CREATE USER IF NOT EXISTS '{schema}'@'%' IDENTIFIED BY '{own_password}';\n\
         GRANT {rights} ON `{schema}`.* TO '{schema}'@'%';\n\
         CREATE USER IF NOT EXISTS '{schema}_migrator'@'%' IDENTIFIED BY '{migrator_password}';\n\
         GRANT ALL ON `{schema}`.* TO '{schema}_migrator'@'%'{migrator_end};\n"
    ))
}

/// The user that only reads the state of MySQL, for the telemetry.
fn monitor_sql(secrets: &Path) -> Result<String, String> {
    let password = password(secrets, "db_password_monitor")?;
    Ok(format!(
        "CREATE USER IF NOT EXISTS 'otel_monitor'@'%' IDENTIFIED BY '{password}';\n\
         GRANT PROCESS, REPLICATION CLIENT ON *.* TO 'otel_monitor'@'%';\n\
         GRANT SELECT ON performance_schema.* TO 'otel_monitor'@'%';\n"
    ))
}

/// A password of MySQL. It goes into the SQL between quotes, so it must not be able to leave them.
/// A control character, as a line end, is there by mistake, and the programs read it differently.
fn password(secrets: &Path, name: &str) -> Result<String, String> {
    let password = write_once(secrets, name, random_text::<24>)?;
    if password.contains(|sign: char| sign == '\'' || sign == '\\' || sign.is_control()) {
        return Err(format!(
            "secrets/{name}.txt holds a quote, a backslash or a control character"
        ));
    }
    Ok(password)
}

/// Copies the example to env/dev.env, or adds the names that env/dev.env lacks.
fn write_settings(root: &Path) -> Result<(), String> {
    let example_path = root.join(SETTINGS_EXAMPLE);
    let example = read_text(&example_path)?;
    let path = root.join(SETTINGS_FILE);
    if !path.exists() {
        return fs::write(&path, example).map_err(|error| failed(&path, error));
    }

    let current = read_text(&path)?;
    let missing = missing_lines(&example, &current);
    if missing.is_empty() {
        return Ok(());
    }
    let separator = if current.ends_with('\n') { "" } else { "\n" };
    let text = format!("{current}{separator}{}\n", missing.join("\n"));
    fs::write(&path, text).map_err(|error| failed(&path, error))
}

/// The settings of the example whose name the current text does not have.
fn missing_lines<'a>(example: &'a str, current: &str) -> Vec<&'a str> {
    let known: HashSet<&str> = current.lines().filter_map(name_of).collect();
    example
        .lines()
        .filter(|line| name_of(line).is_some_and(|name| !known.contains(name)))
        .collect()
}

/// The name of a line `NAME=value`. A comment or an empty line has none.
fn name_of(line: &str) -> Option<&str> {
    let (name, _) = line.split_once('=')?;
    (!name.starts_with('#')).then_some(name)
}

/// A folder that only its owner can open, also when it was there before.
fn create_private_folder(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|error| failed(path, error))?;
    set_mode(path, 0o700)
}

fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    fs::set_permissions(path, Permissions::from_mode(mode)).map_err(|error| failed(path, error))
}

fn read_text(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| failed(path, error))
}

fn failed(path: &Path, error: std::io::Error) -> String {
    format!("{}: {error}", path.display())
}

fn no_random(error: impl std::fmt::Display) -> String {
    format!("the operating system gives no random bytes: {error}")
}
