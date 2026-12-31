//! The compose file of the local stack. The tests only read files; no Docker is needed.

use serde_yaml_ng::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const COMPOSE_FILE: &str = "compose.yaml";
const SETTINGS_FILE: &str = "env/dev.env.example";

/// The containers with an image from outside.
const IMAGES: [&str; 6] = [
    "caddy",
    "mysql",
    "seaweedfs",
    "seaweedfs-init",
    "mailpit",
    "lgtm",
];

/// The containers that are built from docker/workspace.Dockerfile.
const BUILT: [&str; 3] = ["workspace", "server", "migrate"];

/// The containers that run all the time. The others do one thing and end.
const RUNNING: [&str; 6] = ["caddy", "mysql", "seaweedfs", "mailpit", "lgtm", "server"];

const WITH_PORTS: [&str; 5] = ["caddy", "mysql", "seaweedfs", "mailpit", "lgtm"];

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

const WITHOUT_DATABASE: [&str; 2] = ["gateway", "realtime"];

/// The secrets of the generator, beside the two passwords of each schema.
const SECRETS: [&str; 21] = [
    "channels_encryption_key",
    "content_instagram_token",
    "customer_phone_pepper",
    "db_password_monitor",
    "gift_card_code_secret",
    "google_business_token",
    "jwt_active_kid",
    "jwt_public_keys",
    "jwt_signing_keys",
    "magic_link_code_pepper",
    "mfa_secret_key",
    "mysql_root_password",
    "payments_sim_webhook_secret",
    "print_token_kitchen",
    "recipient_hash_salt",
    "sms_auth_token",
    "vapid_private_key",
    "vapid_public_key",
    "whatsapp_app_secret",
    "whatsapp_token",
    "whatsapp_verify_token",
];

/// Ends of the names whose value is a secret.
const SECRET_NAMES: [&str; 4] = ["PASSWORD", "SIGNING_KEYS", "PEPPER", "INTERNAL_KEY"];

// compose.yaml infra

#[test]
fn compose_yaml_infra_defines_every_infra_container() {
    let compose = read_compose();
    for name in IMAGES.iter().chain(&BUILT) {
        assert!(
            compose["services"][name].is_mapping(),
            "{COMPOSE_FILE} has no service {name}"
        );
    }
}

#[test]
fn compose_yaml_infra_pins_every_image_to_a_tag_that_is_not_latest() {
    let compose = read_compose();
    for name in IMAGES {
        let image = image_of(&compose, name);
        assert!(
            is_pinned(image),
            "{name}: {image} has no tag with a digest, or the tag is latest"
        );
    }
    for (name, service) in services(&compose) {
        if let Some(image) = service["image"].as_str() {
            let is_built = !service["build"].is_null();
            assert!(
                is_built || is_pinned(image),
                "{name}: {image} is not pinned"
            );
        }
    }
}

#[test]
fn compose_yaml_infra_uses_the_images_the_platform_asks_for() {
    let compose = read_compose();
    let expected = [
        ("mysql", "mysql:8.4."),
        ("seaweedfs", "chrislusf/seaweedfs:"),
        ("seaweedfs-init", "chrislusf/seaweedfs:"),
        ("mailpit", "axllent/mailpit:"),
        ("lgtm", "grafana/otel-lgtm:"),
        ("caddy", "caddy:2"),
    ];
    for (name, start) in expected {
        let image = image_of(&compose, name);
        assert!(
            image.starts_with(start),
            "{name}: {image} does not start with {start}"
        );
    }
}

#[test]
fn compose_yaml_infra_binds_every_published_port_to_127_0_0_1_except_caddy_which_the_owner_may_open_to_the_bar()
 {
    let compose = read_compose();
    for name in WITH_PORTS {
        let ports = &service(&compose, name)["ports"];
        assert!(
            ports.as_sequence().is_some_and(|ports| !ports.is_empty()),
            "{name} publishes no port"
        );
    }
    for (name, service) in services(&compose) {
        let address = if name == "caddy" {
            "${LAN_BIND:-127.0.0.1}:"
        } else {
            "127.0.0.1:"
        };
        for port in service["ports"].as_sequence().into_iter().flatten() {
            assert!(
                port.as_str().is_some_and(|port| port.starts_with(address)),
                "{name}: the port {port:?} does not start with {address}"
            );
        }
        assert!(
            service["network_mode"].is_null(),
            "{name} leaves the network of compose"
        );
    }
}

#[test]
fn compose_yaml_infra_gives_every_infra_container_a_healthcheck() {
    let compose = read_compose();
    for name in RUNNING {
        let test = &service(&compose, name)["healthcheck"]["test"];
        assert!(!test.is_null(), "{name} has no health check");
    }
}

// compose.yaml secrets

#[test]
fn compose_yaml_secrets_declares_every_secret_the_generator_writes_as_a_file_secret() {
    let compose = read_compose();
    let passwords = SCHEMAS
        .iter()
        .flat_map(|schema| [password_of(schema), migrator_password_of(schema)]);
    let names = SECRETS.iter().map(|name| name.to_string());

    for name in names.chain(passwords) {
        let file = compose["secrets"][name.as_str()]["file"].as_str();
        let expected = format!("./secrets/{name}.txt");
        assert_eq!(file, Some(expected.as_str()), "the secret {name}");
    }
}

#[test]
fn compose_yaml_secrets_keeps_secrets_out_of_environment_values() {
    let compose = read_compose();
    let root_password = &service(&compose, "mysql")["environment"]["MYSQL_ROOT_PASSWORD_FILE"];
    assert_eq!(
        root_password.as_str(),
        Some("/run/secrets/mysql_root_password"),
        "mysql does not read its password from the secret file"
    );

    // A setting is written as NAME=value or as NAME: value.
    for line in read_text(COMPOSE_FILE).lines() {
        for name in SECRET_NAMES {
            assert!(
                !line.contains(&format!("{name}=")) && !line.contains(&format!("{name}:")),
                "{COMPOSE_FILE} gives a secret as a value: {}",
                line.trim()
            );
        }
    }
}

// compose.yaml profiles

#[test]
fn compose_yaml_profiles_gives_only_its_own_database_secrets_and_waits_for_mysql() {
    let compose = read_compose();
    let server = service(&compose, "server");
    let secrets = secrets_of(server);

    for schema in SCHEMAS {
        // The secret is db_password_venue, and the server reads /run/secrets/venue_db_password.
        let expected = (password_of(schema), format!("{schema}_db_password"));
        assert!(
            secrets.contains(&expected),
            "{schema}: server has no secret with source and target {expected:?}"
        );
    }
    let own: BTreeSet<String> = SCHEMAS.map(password_of).into();
    let found: BTreeSet<String> = sources_of(server)
        .into_iter()
        .filter(|name| name.starts_with("db_") || name.starts_with("mysql_"))
        .collect();
    assert_eq!(found, own, "the database secrets of server");
    assert_eq!(condition(server, "mysql"), Some("service_healthy"));
}

#[test]
fn compose_yaml_profiles_gives_the_signing_keys_and_the_pepper_to_identity_only() {
    // identity is a module of the server now.
    let compose = read_compose();
    for secret in [
        "jwt_signing_keys",
        "jwt_active_kid",
        "magic_link_code_pepper",
    ] {
        assert_eq!(readers_of(&compose, secret), ["server"], "{secret}");
    }
}

#[test]
fn compose_yaml_profiles_gives_the_vapid_private_key_to_notify_only() {
    // notify is a module of the server now.
    let compose = read_compose();
    assert_eq!(readers_of(&compose, "vapid_private_key"), ["server"]);
}

// <service>-migrate jobs in compose.yaml

#[test]
fn service_migrate_jobs_in_compose_yaml_runs_bp_migrate_up_once_for_as_its_migrator_user() {
    let compose = read_compose();
    let server = service(&compose, "server");
    assert!(!server["build"].is_null(), "server is not built");
    assert!(
        texts(&server["env_file"]).contains(&"env/dev.env"),
        "server does not read env/dev.env"
    );

    for schema in SCHEMAS {
        let job = service(&compose, job_of(&compose, schema));
        for key in ["build", "profiles", "env_file"] {
            assert_eq!(job[key], server[key], "{schema}: {key} of the job");
        }
        let command = words_of(job);
        assert!(
            command.iter().any(|word| word.ends_with("barpraza-server")),
            "{schema}: {command:?} does not run barpraza-server"
        );
        assert!(
            command.ends_with(&["migrate", "up"]),
            "{schema}: {command:?} does not end with migrate up"
        );
        assert_eq!(job["restart"].as_str(), Some("no"), "{schema}: restart");
    }
}

#[test]
fn service_migrate_jobs_in_compose_yaml_gives_the_job_only_the_migrator_password_and_waits_for_mysql()
 {
    let compose = read_compose();
    let migrator_passwords: BTreeSet<String> = SCHEMAS.map(migrator_password_of).into();
    for schema in SCHEMAS {
        let job = service(&compose, job_of(&compose, schema));
        let found: BTreeSet<String> = sources_of(job).into_iter().collect();
        assert_eq!(
            found, migrator_passwords,
            "{schema}: the secrets of the job"
        );

        let waits_for = job["depends_on"].as_mapping().map_or(0, |list| list.len());
        assert_eq!(waits_for, 1, "{schema}: the job waits for mysql only");
        assert_eq!(
            condition(job, "mysql"),
            Some("service_healthy"),
            "{schema}: the job waits for mysql"
        );
    }
}

#[test]
fn service_migrate_jobs_in_compose_yaml_starts_only_after_its_job_completed_successfully() {
    let compose = read_compose();
    let server = service(&compose, "server");
    for schema in SCHEMAS {
        assert_eq!(
            condition(server, job_of(&compose, schema)),
            Some("service_completed_successfully"),
            "{schema}: server waits for the end of the job"
        );
    }
}

#[test]
fn service_migrate_jobs_in_compose_yaml_has_no_job_for_which_has_no_database() {
    let compose = read_compose();
    let job = sources_of(service(&compose, "migrate"));
    assert!(!job.is_empty(), "the job migrate has no secrets");

    for module in WITHOUT_DATABASE {
        let own_job = &compose["services"][format!("{module}-migrate").as_str()];
        assert!(own_job.is_null(), "{module} has a job of its own");
        for password in [password_of(module), migrator_password_of(module)] {
            let readers = readers_of(&compose, &password);
            assert!(readers.is_empty(), "{module}: {readers:?} get {password}");
        }
    }
}

// limits of the local stack

#[test]
fn limits_of_the_local_stack_lets_one_client_address_place_enough_orders_for_a_whole_e2e_run_since_every_test()
 {
    let name = "ORDERS_PER_IP_PER_HOUR";
    assert!(
        repo_path(SETTINGS_FILE).is_file(),
        "there is no {SETTINGS_FILE}"
    );
    let text = read_text(SETTINGS_FILE);
    let limit: Option<u32> = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .find(|(key, _)| *key == name)
        .and_then(|(_, value)| value.parse().ok());
    assert!(limit >= Some(500), "{name} is {limit:?}, not 500 or more");
}

// mysql

#[test]
fn mysql_has_room_for_the_reports() {
    let compose = read_compose();
    let command = words_of(service(&compose, "mysql")).join(" ");
    // MySQL reads max_connections and max-connections as the same name.
    let options = command.replace('_', "-");
    for option in ["--innodb-buffer-pool-size=1G", "--max-connections=400"] {
        assert!(
            options.split(' ').any(|word| word == option),
            "mysql runs without {option}: {command}"
        );
    }
}

// Names

fn password_of(schema: &str) -> String {
    format!("db_password_{schema}")
}

fn migrator_password_of(schema: &str) -> String {
    format!("db_migrator_password_{schema}")
}

// Services

fn services(compose: &Value) -> impl Iterator<Item = (&str, &Value)> {
    let services = compose["services"].as_mapping().into_iter().flatten();
    services.filter_map(|(name, service)| Some((name.as_str()?, service)))
}

fn service<'a>(compose: &'a Value, name: &str) -> &'a Value {
    let service = &compose["services"][name];
    assert!(service.is_mapping(), "{COMPOSE_FILE} has no service {name}");
    service
}

fn image_of<'a>(compose: &'a Value, name: &str) -> &'a str {
    service(compose, name)["image"]
        .as_str()
        .unwrap_or_else(|| panic!("{name} has no image"))
}

/// True for name:tag@sha256:<64 hex digits>.
fn is_pinned(image: &str) -> bool {
    let Some((name_and_tag, digest)) = image.split_once("@sha256:") else {
        return false;
    };
    let last_part = name_and_tag.rsplit('/').next().unwrap_or(name_and_tag);
    let tag = last_part.split_once(':').map_or("", |(_, tag)| tag);

    !tag.is_empty()
        && tag != "latest"
        && digest.len() == 64
        && digest.chars().all(|letter| letter.is_ascii_hexdigit())
}

/// Source and target of each secret. `- name` is short for both.
fn secrets_of(service: &Value) -> Vec<(String, String)> {
    let secrets = service["secrets"].as_sequence().into_iter().flatten();
    secrets
        .map(|secret| {
            let source = secret.as_str().or(secret["source"].as_str());
            let source = source.unwrap_or_else(|| panic!("the secret {secret:?} has no source"));
            let target = secret["target"].as_str().unwrap_or(source);
            (source.to_string(), target.to_string())
        })
        .collect()
}

fn sources_of(service: &Value) -> Vec<String> {
    let secrets = secrets_of(service).into_iter();
    secrets.map(|(source, _)| source).collect()
}

/// The services that get a secret.
fn readers_of<'a>(compose: &'a Value, secret: &str) -> Vec<&'a str> {
    services(compose)
        .filter(|(_, service)| sources_of(service).iter().any(|source| source == secret))
        .map(|(name, _)| name)
        .collect()
}

/// The one service that gets the password of the migrator user of a schema.
fn job_of<'a>(compose: &'a Value, schema: &str) -> &'a str {
    let readers = readers_of(compose, &migrator_password_of(schema));
    assert_eq!(
        readers,
        ["migrate"],
        "{schema}: the services with the password of its migrator user"
    );
    readers[0]
}

/// What a service waits for before it starts, as service_healthy.
fn condition<'a>(service: &'a Value, other: &str) -> Option<&'a str> {
    service["depends_on"][other]["condition"].as_str()
}

/// The words of entrypoint and command.
fn words_of(service: &Value) -> Vec<&str> {
    [&service["entrypoint"], &service["command"]]
        .into_iter()
        .flat_map(texts)
        .flat_map(str::split_whitespace)
        .collect()
}

/// Compose takes one text or a list of texts.
fn texts(value: &Value) -> Vec<&str> {
    match value {
        Value::String(text) => vec![text],
        Value::Sequence(list) => list.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

// Files

fn read_compose() -> Value {
    serde_yaml_ng::from_str(&read_text(COMPOSE_FILE))
        .unwrap_or_else(|error| panic!("{COMPOSE_FILE} is not valid YAML: {error}"))
}

fn read_text(path: &str) -> String {
    fs::read_to_string(repo_path(path))
        .unwrap_or_else(|error| panic!("{path} cannot be read: {error}"))
}

fn repo_path(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path)
}
