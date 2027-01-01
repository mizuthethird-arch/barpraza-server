//! The compose file of the local stack. The tests only read files; no Docker is needed.

use saphyr::{LoadableYamlNode, YamlOwned};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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

/// The secrets that the server reads, beside the password of each schema.
const SERVER_SECRETS: [&str; 19] = [
    "channels_encryption_key",
    "content_instagram_token",
    "customer_phone_pepper",
    "gift_card_code_secret",
    "google_business_token",
    "jwt_active_kid",
    "jwt_public_keys",
    "jwt_signing_keys",
    "magic_link_code_pepper",
    "mfa_secret_key",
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

/// The mounts of a container with the repository. The two tmpfs hide the real secrets:
/// the SQL in docker/mysql holds the passwords of the users.
const REPOSITORY_MOUNTS: [&str; 4] = [
    ".:/workspace",
    "cargo-registry:/usr/local/cargo/registry",
    "tmpfs:/workspace/secrets",
    "tmpfs:/workspace/docker/mysql",
];

/// Keys that no service has. The first five bring files or settings in past the lists of volumes
/// and secrets; with the short key tmpfs, `docker compose run --volume` cannot replace the mount.
/// network_mode leaves the network of compose. The last three open the machine to the container.
const FORBIDDEN_KEYS: [&str; 9] = [
    "tmpfs",
    "configs",
    "volumes_from",
    "extends",
    "<<",
    "network_mode",
    "privileged",
    "devices",
    "cap_add",
];

/// Ends of the names whose value is a secret.
const SECRET_NAMES: [&str; 8] = [
    "PASSWORD", "PASS", "SECRET", "KEY", "KEYS", "TOKEN", "PEPPER", "SALT",
];

/// `mysqladmin ping` is green even with a wrong password, and the process list shows a password
/// behind -p. Compose turns $$ into $.
const MYSQL_CHECK: &str = "MYSQL_PWD=$$(cat /run/secrets/mysql_root_password) \
     mysql -h 127.0.0.1 -uroot -e 'select 1'";

const SEAWEEDFS_CHECK: &str = "wget -q --spider http://127.0.0.1:9333/cluster/status \
     && wget -q --spider http://127.0.0.1:8888/";

/// With `set -e` a bucket that cannot be made ends the run with an error.
const MAKE_BUCKETS: &str = r#"set -e
for bucket in bp-media bp-photos bp-exports bp-invoices; do
  echo s3.bucket.list | weed shell -master=seaweedfs:9333 | grep -qw "$$bucket" || echo "s3.bucket.create -name $$bucket" | weed shell -master=seaweedfs:9333
done
"#;

/// What makes the services work: the service, the key and its exact value.
/// Only Caddy may be opened to the Wi-Fi of the bar. Every other port stays on this machine.
#[rustfmt::skip]
const EXACT_VALUES: [(&str, &str, &[&str]); 19] = [
    ("mysql", "command", &[
        "--binlog-expire-logs-seconds=604800",
        "--max-connections=400",
        "--innodb-buffer-pool-size=1G",
    ]),
    ("seaweedfs", "command", &["server", "-s3", "-dir=/data"]),
    ("seaweedfs-init", "entrypoint", &["/bin/sh", "-c"]),
    ("seaweedfs-init", "command", &[MAKE_BUCKETS]),

    ("caddy", "healthcheck.test", &["CMD", "wget", "-q", "--spider", "http://127.0.0.1:2019/config/"]),
    ("mysql", "healthcheck.test", &["CMD-SHELL", MYSQL_CHECK]),
    ("seaweedfs", "healthcheck.test", &["CMD-SHELL", SEAWEEDFS_CHECK]),
    ("mailpit", "healthcheck.test", &["CMD", "/mailpit", "readyz"]),
    ("lgtm", "healthcheck.test", &["CMD-SHELL", "curl -sf http://127.0.0.1:3000/api/health"]),
    ("server", "healthcheck.test", &["CMD", "bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/3000"]),

    ("caddy", "ports", &["${LAN_BIND:-127.0.0.1}:80:80", "${LAN_BIND:-127.0.0.1}:443:443"]),
    ("mysql", "ports", &["127.0.0.1:3306:3306"]),
    ("seaweedfs", "ports", &["127.0.0.1:8333:8333"]),
    ("mailpit", "ports", &["127.0.0.1:1025:1025", "127.0.0.1:8025:8025"]),
    ("lgtm", "ports", &["127.0.0.1:3001:3000", "127.0.0.1:4317:4317", "127.0.0.1:4318:4318"]),
    ("seaweedfs-init", "ports", &[]),
    ("workspace", "ports", &[]),
    ("migrate", "ports", &[]),
    ("server", "ports", &[]),
];

// compose.yaml infra

#[test]
fn compose_yaml_infra_defines_every_infra_container() {
    let compose = read_compose();
    for name in IMAGES.iter().chain(&BUILT) {
        assert!(
            at(&compose, &["services", name]).is_some_and(YamlOwned::is_mapping),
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
        if let Some(image) = text_at(service, &["image"]) {
            let is_built = !is_empty(at(service, &["build"]));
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
    assert_no_faults(&wrong_values(&read_compose(), "ports"));
}

#[test]
fn compose_yaml_infra_gives_every_infra_container_a_healthcheck() {
    let compose = read_compose();
    let mut faults = wrong_values(&compose, "healthcheck.test");
    for (name, service) in services(&compose) {
        if at(service, &["healthcheck", "disable"]).is_some() {
            faults.push(format!("{name}: the health check has the key disable"));
        }
    }
    assert_no_faults(&faults);
}

#[test]
fn every_service_runs_its_exact_command() {
    let compose = read_compose();
    let mut faults = wrong_values(&compose, "entrypoint");
    faults.extend(wrong_values(&compose, "command"));
    assert_no_faults(&faults);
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
        let file = text_at(&compose, &["secrets", &name, "file"]);
        let expected = format!("./secrets/{name}.txt");
        assert_eq!(file, Some(expected.as_str()), "the secret {name}");
    }
}

#[test]
fn compose_yaml_secrets_keeps_secrets_out_of_environment_values() {
    let compose = read_compose();
    let mysql = service(&compose, "mysql");
    assert_eq!(
        text_at(mysql, &["environment", "MYSQL_ROOT_PASSWORD_FILE"]),
        Some("/run/secrets/mysql_root_password"),
        "mysql does not read its password from the secret file"
    );

    let mut settings = Vec::new();
    add_settings_of(&compose, &mut settings);
    settings.extend(settings_of_example());
    let mut faults = Vec::new();
    for (name, value) in settings {
        let secret = name.strip_suffix("_FILE").unwrap_or(&name);
        let is_secret = SECRET_NAMES.iter().any(|end| secret.ends_with(end));
        let is_file = secret != name && value.starts_with("/run/secrets/");
        if is_secret && !is_file {
            faults.push(format!("{name} is not the path of a file in /run/secrets"));
        }
    }
    assert_no_faults(&faults);
}

#[test]
fn every_service_has_only_its_own_mounts_and_secrets() {
    let compose = read_compose();
    let migrator_passwords = SCHEMAS.map(migrator_password_of).to_vec();
    let mut server_secrets = SCHEMAS.map(password_of).to_vec();
    server_secrets.extend(SERVER_SECRETS.map(String::from));
    let root_password = vec!["mysql_root_password".to_string()];
    let mysql_mounts = [
        "./docker/mysql/01-databases.sql:/docker-entrypoint-initdb.d/01-databases.sql",
        "mysql-data:/var/lib/mysql",
    ];

    // The service, all of its mounts and all of its secrets.
    let table: [(&str, &[&str], Vec<String>); 9] = [
        ("workspace", &REPOSITORY_MOUNTS, vec![]),
        ("migrate", &REPOSITORY_MOUNTS, migrator_passwords),
        ("server", &REPOSITORY_MOUNTS, server_secrets),
        ("caddy", &["caddy-data:/data"], vec![]),
        ("mysql", &mysql_mounts, root_password),
        ("seaweedfs", &["seaweedfs-data:/data"], vec![]),
        ("seaweedfs-init", &[], vec![]),
        ("mailpit", &[], vec![]),
        ("lgtm", &["lgtm-data:/data"], vec![]),
    ];

    let mut faults = Vec::new();
    for (name, service) in services(&compose) {
        let Some((_, mounts, secrets)) = table.iter().find(|row| row.0 == name) else {
            faults.push(format!("{name} is not in the table of this test"));
            continue;
        };
        let found = list_at(service, "volumes").iter().map(mount_of).collect();
        let expected = mounts.iter().map(|mount| mount.to_string()).collect();
        for difference in differences(found, expected) {
            faults.push(format!("{name}: the mount {difference}"));
        }
        for difference in differences(sources_of(service), secrets.clone()) {
            faults.push(format!("{name}: the secret {difference}"));
        }
        for key in FORBIDDEN_KEYS {
            if at(service, &[key]).is_some() {
                faults.push(format!("{name} has the key {key}"));
            }
        }
    }

    // A volume by name can be a folder of the machine too, with driver_opts.
    let volumes = at(&compose, &["volumes"]).and_then(YamlOwned::as_mapping);
    for (name, options) in volumes.into_iter().flatten() {
        if !options.is_null() {
            let name = name.as_str().unwrap_or_default();
            faults.push(format!("the volume {name} has options"));
        }
    }
    assert_no_faults(&faults);
}

#[test]
fn settings_of_the_server_name_every_secret_file_it_gets() {
    let compose = read_compose();
    let expected = secrets_of(service(&compose, "server"))
        .into_iter()
        .map(|(_, target)| {
            let name = match target.as_str() {
                "print_token_kitchen" => "SEED_PRINT_TOKEN".to_string(),
                _ => target.to_uppercase(),
            };
            format!("{name}_FILE=/run/secrets/{target}")
        })
        .collect();
    let found = settings_of_example()
        .into_iter()
        .filter(|(name, _)| name.ends_with("_FILE"))
        .map(|(name, path)| format!("{name}={path}"))
        .collect();
    assert_no_faults(&differences(found, expected));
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
    assert!(!is_empty(at(server, &["build"])), "server is not built");
    assert!(
        texts(at(server, &["env_file"])).contains(&"env/dev.env"),
        "server does not read env/dev.env"
    );

    for schema in SCHEMAS {
        let job = service(&compose, job_of(&compose, schema));
        for key in ["build", "profiles", "env_file"] {
            assert_eq!(
                at(job, &[key]),
                at(server, &[key]),
                "{schema}: {key} of the job"
            );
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
        assert_eq!(text_at(job, &["restart"]), Some("no"), "{schema}: restart");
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

        let waits_for = at(job, &["depends_on"])
            .and_then(YamlOwned::as_mapping)
            .map_or(0, |list| list.len());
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
        let own_job = at(&compose, &["services", &format!("{module}-migrate")]);
        assert!(is_empty(own_job), "{module} has a job of its own");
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
    let limit: Option<u32> = settings_of_example()
        .into_iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, value)| value.parse().ok());
    assert!(limit >= Some(500), "{name} is {limit:?}, not 500 or more");
}

// No secret in an image or in the wrong container

#[test]
fn image_build_gets_no_file_of_the_docker_folder() {
    let compose = read_compose();
    for name in BUILT {
        let build = at(service(&compose, name), &["build"]);
        let context = build.and_then(|build| text_at(build, &["context"]).or(build.as_str()));
        let folder = context.map(|folder| folder.trim_start_matches("./").trim_end_matches('/'));
        assert_eq!(folder, Some("docker"), "{name}: the folder of the build");
    }

    // Docker reads this file first, and then not docker/.dockerignore.
    let other_file = "docker/workspace.Dockerfile.dockerignore";
    assert!(
        !repo_path(other_file).exists(),
        "{other_file} replaces docker/.dockerignore"
    );
    let text = read_text("docker/.dockerignore");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines, ["*"], "docker/.dockerignore is not the one line *");
}

#[test]
fn secret_folders_are_in_git() {
    // The disk is no proof: in the container of the tests a tmpfs hides both files.
    let files = ["docker/mysql/.gitkeep", "secrets/.gitkeep"];
    assert_eq!(
        tracked_files(&files),
        files,
        "the files that git tracks. An ignored file needs git add -f"
    );
}

#[test]
fn gitignore_keeps_secrets_out_of_git() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("compose_gitignore");
    if root.exists() {
        fs::remove_dir_all(&root).expect("the old repository can be removed");
    }
    let secret_files = [
        "a.key",
        "docker/caddy/b.key",
        ".env.local",
        "env/.env.local",
        "secrets/x.txt",
        "docker/mysql/01-databases.sql",
        "env/dev.env",
    ];
    for file in secret_files.iter().chain(&[SETTINGS_FILE]) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().expect("a file is in a folder"))
            .expect("the folder can be created");
        fs::write(path, "planted").expect("the file can be planted");
    }
    fs::write(root.join(".gitignore"), read_text(".gitignore")).expect("it can be written");

    lines_of_git(&root, &["init", "--quiet"]);
    lines_of_git(&root, &["add", "--all"]);
    let tracked = lines_of_git(&root, &["ls-files"]);
    assert_eq!(
        tracked,
        [".gitignore", SETTINGS_FILE],
        "the files that git add --all takes"
    );
}

// One YAML reader

#[test]
fn saphyr_is_the_only_yaml_reader() {
    let files = tracked_files(&["Cargo.lock", "*Cargo.toml"]);
    for file in ["Cargo.lock", "Cargo.toml", "app/Cargo.toml"] {
        assert!(files.iter().any(|found| found == file), "git has no {file}");
    }
    let with_old_reader: Vec<String> = files
        .into_iter()
        .filter(|file| read_text(file).contains("serde_yaml_ng"))
        .collect();
    assert!(
        with_old_reader.is_empty(),
        "serde_yaml_ng is in {with_old_reader:?}, but the tests read YAML with saphyr"
    );
}

// Names

fn password_of(schema: &str) -> String {
    format!("db_password_{schema}")
}

fn migrator_password_of(schema: &str) -> String {
    format!("db_migrator_password_{schema}")
}

// Services

fn services(compose: &YamlOwned) -> impl Iterator<Item = (&str, &YamlOwned)> {
    let services = at(compose, &["services"]).and_then(YamlOwned::as_mapping);
    services
        .into_iter()
        .flatten()
        .filter_map(|(name, service)| Some((name.as_str()?, service)))
}

fn service<'a>(compose: &'a YamlOwned, name: &str) -> &'a YamlOwned {
    at(compose, &["services", name])
        .filter(|service| service.is_mapping())
        .unwrap_or_else(|| panic!("{COMPOSE_FILE} has no service {name}"))
}

fn image_of<'a>(compose: &'a YamlOwned, name: &str) -> &'a str {
    text_at(service(compose, name), &["image"]).unwrap_or_else(|| panic!("{name} has no image"))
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
fn secrets_of(service: &YamlOwned) -> Vec<(String, String)> {
    list_at(service, "secrets")
        .iter()
        .map(|secret| {
            let source = secret.as_str().or(text_at(secret, &["source"]));
            let source = source.unwrap_or_else(|| panic!("the secret {secret:?} has no source"));
            let target = text_at(secret, &["target"]).unwrap_or(source);
            (source.to_string(), target.to_string())
        })
        .collect()
}

fn sources_of(service: &YamlOwned) -> Vec<String> {
    let secrets = secrets_of(service).into_iter();
    secrets.map(|(source, _)| source).collect()
}

/// The services that get a secret.
fn readers_of<'a>(compose: &'a YamlOwned, secret: &str) -> Vec<&'a str> {
    services(compose)
        .filter(|(_, service)| sources_of(service).iter().any(|source| source == secret))
        .map(|(name, _)| name)
        .collect()
}

/// The one service that gets the password of the migrator user of a schema.
fn job_of<'a>(compose: &'a YamlOwned, schema: &str) -> &'a str {
    let readers = readers_of(compose, &migrator_password_of(schema));
    assert_eq!(
        readers,
        ["migrate"],
        "{schema}: the services with the password of its migrator user"
    );
    readers[0]
}

/// What a service waits for before it starts, as service_healthy.
fn condition<'a>(service: &'a YamlOwned, other: &str) -> Option<&'a str> {
    text_at(service, &["depends_on", other, "condition"])
}

/// The words of entrypoint and command.
fn words_of(service: &YamlOwned) -> Vec<&str> {
    ["entrypoint", "command"]
        .into_iter()
        .flat_map(|key| texts(at(service, &[key])))
        .flat_map(str::split_whitespace)
        .collect()
}

/// source:target, as `.:/workspace`. A tmpfs has no source.
fn mount_of(volume: &YamlOwned) -> String {
    let (source, target) = if let Some(text) = volume.as_str() {
        let mut parts = text.split(':');
        (parts.next(), parts.next())
    } else if text_at(volume, &["type"]) == Some("tmpfs") {
        (Some("tmpfs"), text_at(volume, &["target"]))
    } else {
        (text_at(volume, &["source"]), text_at(volume, &["target"]))
    };
    let [source, target] = [source, target].map(|path| path.unwrap_or("nothing"));
    format!("{source}:{target}")
}

/// One line for each row of EXACT_VALUES with this key that compose.yaml does not fit.
fn wrong_values(compose: &YamlOwned, key: &str) -> Vec<String> {
    let path: Vec<&str> = key.split('.').collect();
    EXACT_VALUES
        .iter()
        .filter(|(_, row_key, _)| *row_key == key)
        .filter_map(|(name, _, expected)| {
            let found = texts(at(service(compose, name), &path));
            (found != *expected).then(|| format!("{name}: {key} is {found:?}, not {expected:?}"))
        })
        .collect()
}

// Settings

/// Adds name and value of each setting: `NAME: value`, and `NAME=value` in a text.
fn add_settings_of(value: &YamlOwned, settings: &mut Vec<(String, String)>) {
    if let Some(mapping) = value.as_mapping() {
        for (name, value) in mapping {
            if !value.is_mapping() && !value.is_sequence() {
                let [name, value] = [name, value].map(|text| text.as_str().unwrap_or_default());
                settings.push((name.to_string(), value.to_string()));
            }
            add_settings_of(value, settings);
        }
    } else if let YamlOwned::Sequence(list) = value {
        for entry in list {
            add_settings_of(entry, settings);
        }
    } else if let Some(text) = value.as_str() {
        let pairs = text
            .split_whitespace()
            .filter_map(|word| word.split_once('='));
        settings.extend(pairs.map(|(name, value)| (name.to_string(), value.to_string())));
    }
}

/// Name and value of each setting in env/dev.env.example.
fn settings_of_example() -> Vec<(String, String)> {
    read_text(SETTINGS_FILE)
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .collect()
}

/// Compose takes one text or a list of texts. Any other entry of a list is named, not left out.
fn texts(value: Option<&YamlOwned>) -> Vec<&str> {
    match value {
        Some(YamlOwned::Sequence(list)) => list
            .iter()
            .map(|entry| entry.as_str().unwrap_or("<not a text>"))
            .collect(),
        Some(value) => value.as_str().into_iter().collect(),
        None => Vec::new(),
    }
}

// YAML

/// The value behind several keys, one inside the other.
fn at<'a>(value: &'a YamlOwned, keys: &[&str]) -> Option<&'a YamlOwned> {
    keys.iter()
        .try_fold(value, |value, key| value.as_mapping_get(key))
}

fn text_at<'a>(value: &'a YamlOwned, keys: &[&str]) -> Option<&'a str> {
    at(value, keys).and_then(YamlOwned::as_str)
}

/// The entries of a list. A missing list has none.
fn list_at<'a>(value: &'a YamlOwned, key: &str) -> &'a [YamlOwned] {
    match at(value, &[key]) {
        Some(YamlOwned::Sequence(list)) => list,
        _ => &[],
    }
}

/// True when the key is missing or has no value.
fn is_empty(value: Option<&YamlOwned>) -> bool {
    value.is_none_or(YamlOwned::is_null)
}

// Checks

/// One line for each entry that only one of the two lists has. An entry can be there twice.
fn differences(found: Vec<String>, mut expected: Vec<String>) -> Vec<String> {
    let mut lines = Vec::new();
    for entry in found {
        match expected.iter().position(|other| *other == entry) {
            Some(index) => {
                expected.remove(index);
            }
            None => lines.push(format!("{entry} is too much")),
        }
    }
    lines.extend(expected.iter().map(|entry| format!("{entry} is missing")));
    lines
}

fn assert_no_faults(faults: &[String]) {
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

// Files

fn read_compose() -> YamlOwned {
    let documents = YamlOwned::load_from_str(&read_text(COMPOSE_FILE))
        .unwrap_or_else(|error| panic!("{COMPOSE_FILE} is not valid YAML: {error}"));
    match <[YamlOwned; 1]>::try_from(documents) {
        Ok([document]) => document,
        Err(_) => panic!("{COMPOSE_FILE} is not one YAML document"),
    }
}

/// The files of the repository that git tracks, by their paths or patterns.
fn tracked_files(paths: &[&str]) -> Vec<String> {
    let mut arguments = vec!["ls-files", "--"];
    arguments.extend(paths);
    lines_of_git(&repo_path(""), &arguments)
}

/// Runs git without the settings of the machine and gives the lines that it prints.
fn lines_of_git(folder: &Path, arguments: &[&str]) -> Vec<String> {
    let output = Command::new("git")
        // The files can belong to another user than the tests, as in a container.
        .args(["-c", "safe.directory=*"])
        // The list of ignored files of the user would hide a gap in .gitignore.
        .args(["-c", "core.excludesFile=/dev/null"])
        .args(arguments)
        .current_dir(folder)
        // A git hook that starts the tests sets these, and git would use another repository.
        .env_remove("GIT_DIR")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_WORK_TREE")
        .output()
        .unwrap_or_else(|error| panic!("git does not start: {error}"));
    assert!(
        output.status.success(),
        "git {arguments:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).expect("git prints UTF-8");
    text.lines().map(str::to_string).collect()
}

fn read_text(path: &str) -> String {
    fs::read_to_string(repo_path(path))
        .unwrap_or_else(|error| panic!("{path} cannot be read: {error}"))
}

fn repo_path(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path)
}
