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

/// The folders with the real secrets. The SQL in docker/mysql holds the passwords of the users.
const SECRET_FOLDERS: [&str; 2] = ["secrets", "docker/mysql"];

/// Ends of the names whose value is a secret.
const SECRET_NAMES: [&str; 4] = ["PASSWORD", "SIGNING_KEYS", "PEPPER", "INTERNAL_KEY"];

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
    let compose = read_compose();
    for name in WITH_PORTS {
        let ports = list_at(service(&compose, name), "ports");
        assert!(!ports.is_empty(), "{name} publishes no port");
    }
    for (name, service) in services(&compose) {
        let address = if name == "caddy" {
            "${LAN_BIND:-127.0.0.1}:"
        } else {
            "127.0.0.1:"
        };
        for port in list_at(service, "ports") {
            assert!(
                port.as_str().is_some_and(|port| port.starts_with(address)),
                "{name}: the port {port:?} does not start with {address}"
            );
        }
        assert!(
            is_empty(at(service, &["network_mode"])),
            "{name} leaves the network of compose"
        );
    }
}

#[test]
fn compose_yaml_infra_gives_every_infra_container_a_healthcheck() {
    let compose = read_compose();
    for name in RUNNING {
        let test = at(service(&compose, name), &["healthcheck", "test"]);
        assert!(!is_empty(test), "{name} has no health check");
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

#[test]
fn mysql_health_check_signs_in_with_the_root_password() {
    let compose = read_compose();
    let check = texts(at(service(&compose, "mysql"), &["healthcheck", "test"])).join(" ");
    // Without quotes the words are the same in every way to write them.
    let plain = check.replace(['"', '\''], " ");
    let words: Vec<&str> = plain.split_whitespace().collect();
    let mut problems = Vec::new();

    if plain.contains("mysqladmin") {
        problems.push("mysqladmin ping is green even with a wrong password");
    }
    if !words
        .iter()
        .any(|word| *word == "mysql" || word.ends_with("/mysql"))
    {
        problems.push("the client mysql is not called");
    }
    if !is_host_127_0_0_1(&words) {
        problems.push("no -h 127.0.0.1: the first start answers on the socket before it is ready");
    }
    if !words.join(" ").to_lowercase().contains("select 1") {
        problems.push("no select 1: nothing is asked behind the login");
    }
    if words
        .iter()
        .any(|word| word.starts_with("-p") || word.starts_with("--password"))
    {
        problems.push("the password stands behind -p, where the process list shows it");
    }
    if !plain.contains("MYSQL_PWD=") || !plain.contains("/run/secrets/mysql_root_password") {
        problems.push("MYSQL_PWD does not get the password of /run/secrets/mysql_root_password");
    }
    assert!(
        problems.is_empty(),
        "mysql: the health check {check:?} is not right:\n{}",
        problems.join("\n")
    );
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
fn containers_with_the_repository_do_not_see_the_secret_folders() {
    let compose = read_compose();
    let mut problems = Vec::new();
    for name in BUILT {
        let service = service(&compose, name);
        for folder in SECRET_FOLDERS {
            let target = format!("/workspace/{folder}");
            let types: Vec<&str> = list_at(service, "volumes")
                .iter()
                .filter(|volume| target_of(volume) == target)
                .map(|volume| text_at(volume, &["type"]).unwrap_or("the short form"))
                .collect();
            if types != ["tmpfs"] {
                problems.push(format!(
                    "{name}: volumes must hide {target} with one tmpfs, but has {types:?}"
                ));
            }

            let short_key = texts(at(service, &["tmpfs"]));
            if short_key.iter().any(|entry| entry.starts_with(&target)) {
                problems.push(format!(
                    "{name}: the short key tmpfs: has {target}, so --volume cannot replace it"
                ));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{COMPOSE_FILE} shows secrets:\n{}",
        problems.join("\n")
    );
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

/// The path in the container, of `source:/path:ro` or `target: /path`.
fn target_of(volume: &YamlOwned) -> &str {
    let short = volume.as_str().and_then(|text| text.split(':').nth(1));
    let target = short.or(text_at(volume, &["target"])).unwrap_or_default();
    target.trim_end_matches('/')
}

/// True for `-h 127.0.0.1`, `-h127.0.0.1`, `--host 127.0.0.1` and `--host=127.0.0.1`.
fn is_host_127_0_0_1(words: &[&str]) -> bool {
    let in_two_words = words
        .windows(2)
        .any(|pair| matches!(pair, ["-h" | "--host", "127.0.0.1"]));
    in_two_words || words.contains(&"-h127.0.0.1") || words.contains(&"--host=127.0.0.1")
}

/// Compose takes one text or a list of texts.
fn texts(value: Option<&YamlOwned>) -> Vec<&str> {
    match value {
        Some(YamlOwned::Sequence(list)) => list.iter().filter_map(YamlOwned::as_str).collect(),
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
