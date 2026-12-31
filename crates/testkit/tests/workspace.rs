//! The layout of the workspace: members, borders between modules, lints, crates and profiles.
//! The tests only read the Cargo.toml files. They collect every problem before they fail.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

const SHARED_CRATES: [&str; 3] = ["kernel", "contracts", "testkit"];

const MODULES: [&str; 21] = [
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

/// Every other external crate needs a comment with its reason in the root Cargo.toml.
const CRATES_WITHOUT_A_REASON: [&str; 15] = [
    "tokio",
    "axum",
    "sqlx",
    "serde",
    "serde_json",
    "thiserror",
    "tracing",
    "tracing-subscriber",
    "jsonwebtoken",
    "argon2",
    "time",
    "uuid",
    "reqwest",
    "tower",
    "tower-http",
];

const CAST_LINTS: [&str; 4] = [
    "cast_possible_truncation",
    "cast_sign_loss",
    "cast_possible_wrap",
    "cast_precision_loss",
];

const DEPENDENCY_SECTIONS: [&str; 3] = ["dependencies", "build-dependencies", "dev-dependencies"];

#[test]
fn workspace_has_every_member() {
    let expected: BTreeSet<String> = expected_members().into_iter().collect();
    let listed = listed_members(&read_manifest("Cargo.toml"));

    let mut problems = Vec::new();
    for member in expected.difference(&listed) {
        problems.push(format!("{member} is not a workspace member"));
    }
    for member in listed.difference(&expected) {
        problems.push(format!("{member} is a member that the plan does not name"));
    }
    assert_no_problems(&problems);

    // `cargo test -p <name>` uses the package name, so it is the name of the folder.
    let members = read_members();
    for (member, manifest) in &members {
        let folder_name = last_part(member);
        if find(manifest, &["package", "name"]) != Some(&Value::from(folder_name)) {
            problems.push(format!("{member}: the package name is not {folder_name}"));
        }
    }
    if !has_binary(&members["app"], "barpraza-server") {
        problems.push("app: there is no [[bin]] with the name barpraza-server".to_string());
    }
    assert_no_problems(&problems);
}

#[test]
fn modules_depend_only_on_kernel_and_contracts() {
    let root = read_manifest("Cargo.toml");
    let members = read_members();
    let kernel_and_contracts = BTreeSet::from(["kernel".to_string(), "contracts".to_string()]);

    let mut problems = Vec::new();
    for module in MODULES {
        let manifest = &members[&format!("modules/{module}")];

        let normal = path_dependencies(&root, manifest, "dependencies");
        if normal != kernel_and_contracts {
            problems.push(format!(
                "{module}: the path dependencies are {normal:?}, not kernel and contracts"
            ));
        }
        for name in path_dependencies(&root, manifest, "build-dependencies") {
            if !kernel_and_contracts.contains(&name) {
                problems.push(format!("{module}: {name} is a build dependency"));
            }
        }
        for name in path_dependencies(&root, manifest, "dev-dependencies") {
            if name != "testkit" && !kernel_and_contracts.contains(&name) {
                problems.push(format!("{module}: {name} is a dev dependency"));
            }
        }
    }
    assert_no_problems(&problems);
}

#[test]
fn lints_are_inherited() {
    let root = read_manifest("Cargo.toml");
    let mut problems = Vec::new();
    check_lint(&root, "rust", "unsafe_code", "forbid", &mut problems);
    check_lint(&root, "clippy", "unwrap_used", "deny", &mut problems);
    assert_no_problems(&problems);

    for (member, manifest) in read_members() {
        if find(&manifest, &["lints", "workspace"]) != Some(&Value::from(true)) {
            problems.push(format!("{member}: [lints] workspace = true is missing"));
        }
    }
    assert_no_problems(&problems);
}

#[test]
fn external_crates_are_listed() {
    let root_text = read_text("Cargo.toml");
    let root = read_manifest("Cargo.toml");

    let mut external = external_crates("Cargo.toml", workspace_dependencies(&root));
    for (member, manifest) in read_members() {
        for section in DEPENDENCY_SECTIONS {
            external.extend(external_crates(&member, dependencies(&manifest, section)));
        }
    }

    let mut problems = Vec::new();
    for krate in external {
        let is_listed = CRATES_WITHOUT_A_REASON.contains(&krate.name.as_str());
        if !is_listed && !has_reason(&root_text, &krate.key) {
            problems.push(format!(
                "{}: {} is not in the list and has no comment with a reason on its line in the root Cargo.toml",
                krate.used_in, krate.name
            ));
        }
    }
    assert_no_problems(&problems);
}

#[test]
fn release_profile_and_casts_are_checked() {
    let root = read_manifest("Cargo.toml");
    let mut problems = Vec::new();
    for lint in CAST_LINTS {
        check_lint(&root, "clippy", lint, "deny", &mut problems);
    }
    let overflow_checks = ["profile", "release", "overflow-checks"];
    check_value(&root, &overflow_checks, Value::from(true), &mut problems);
    assert_no_problems(&problems);
}

#[test]
fn test_builds_are_small() {
    let root = read_manifest("Cargo.toml");
    let expected = [
        (vec!["debug"], Value::from(false)),
        (vec!["strip"], Value::from("symbols")),
        (vec!["package", "*", "debug"], Value::from(false)),
        (vec!["package", "argon2", "opt-level"], Value::from(3)),
        (vec!["package", "blake2", "opt-level"], Value::from(3)),
    ];

    let mut problems = Vec::new();
    for (keys, value) in expected {
        let path = [vec!["profile", "dev"], keys].concat();
        check_value(&root, &path, value, &mut problems);
    }
    assert_no_problems(&problems);
}

#[test]
fn resolver_is_the_newest() {
    let mut problems = Vec::new();
    let resolver = ["workspace", "resolver"];
    check_value(
        &read_manifest("Cargo.toml"),
        &resolver,
        Value::from("3"),
        &mut problems,
    );
    assert_no_problems(&problems);
}

#[test]
fn app_depends_on_every_module() {
    let root = read_manifest("Cargo.toml");
    let app = read_manifest("app/Cargo.toml");
    let found = path_dependencies(&root, &app, "dependencies");

    let problems: Vec<String> = MODULES
        .iter()
        .filter(|module| !found.contains(**module))
        .map(|module| format!("app does not depend on {module}"))
        .collect();
    assert_no_problems(&problems);
}

#[test]
fn kernel_and_contracts_depend_on_no_module() {
    let root = read_manifest("Cargo.toml");
    let mut problems = Vec::new();
    for name in ["kernel", "contracts"] {
        let manifest = read_manifest(&format!("crates/{name}/Cargo.toml"));
        for section in DEPENDENCY_SECTIONS {
            for dependency in path_dependencies(&root, &manifest, section) {
                if MODULES.contains(&dependency.as_str()) {
                    problems.push(format!("{name} has the module {dependency} in {section}"));
                }
            }
        }
    }
    assert_no_problems(&problems);
}

/// The test files of app can only reach code in a library, not code in main.rs.
#[test]
fn app_has_a_library() {
    let mut problems = Vec::new();

    let library = "app/src/lib.rs";
    if !repo_root().join(library).is_file() {
        problems.push(format!("{library} is missing"));
    } else if !declared_modules(&read_text(library)).contains(&"pub mod modules;".to_string()) {
        problems.push(format!("{library} has no line: pub mod modules;"));
    }
    for line in declared_modules(&read_text("app/src/main.rs")) {
        problems.push(format!(
            "app/src/main.rs has `{line}`, it belongs in lib.rs"
        ));
    }
    assert_no_problems(&problems);
}

// Members

fn expected_members() -> Vec<String> {
    let mut members = vec!["app".to_string()];
    members.extend(SHARED_CRATES.map(|name| format!("crates/{name}")));
    members.extend(MODULES.map(|name| format!("modules/{name}")));
    members
}

/// The members of the root Cargo.toml. An entry such as "modules/*" stands for all crates in it.
fn listed_members(root: &Table) -> BTreeSet<String> {
    let mut members = BTreeSet::new();
    let entries = find(root, &["workspace", "members"]).and_then(Value::as_array);
    for entry in entries.into_iter().flatten().filter_map(Value::as_str) {
        match entry.strip_suffix("/*") {
            Some(folder) => members.extend(crates_in(folder)),
            None => {
                members.insert(entry.trim_end_matches('/').to_string());
            }
        }
    }
    members
}

fn crates_in(folder: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(repo_root().join(folder)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.path().join("Cargo.toml").is_file())
        .map(|entry| format!("{folder}/{}", entry.file_name().to_string_lossy()))
        .collect()
}

/// The manifests of all 25 members. Fails with the list of those that are not there.
fn read_members() -> BTreeMap<String, Table> {
    let expected = expected_members();
    let missing: Vec<String> = expected
        .iter()
        .map(|member| format!("{member}/Cargo.toml"))
        .filter(|path| !repo_root().join(path).is_file())
        .map(|path| format!("{path} is missing"))
        .collect();
    assert_no_problems(&missing);

    expected
        .into_iter()
        .map(|member| {
            let manifest = read_manifest(&format!("{member}/Cargo.toml"));
            (member, manifest)
        })
        .collect()
}

fn has_binary(manifest: &Table, name: &str) -> bool {
    let binaries = manifest.get("bin").and_then(Value::as_array);
    binaries
        .into_iter()
        .flatten()
        .any(|binary| binary.get("name") == Some(&Value::from(name)))
}

/// The lines that declare a module, such as `mod cli;` or `pub mod cli;`.
fn declared_modules(source: &str) -> Vec<String> {
    source
        .lines()
        .map(str::trim)
        .filter(|line| {
            line.starts_with("mod ") || (line.starts_with("pub") && line.contains(" mod "))
        })
        .map(str::to_string)
        .collect()
}

// Dependencies

struct ExternalCrate {
    /// The name in Cargo.toml. It differs from the crate name after a rename.
    key: String,
    name: String,
    used_in: String,
}

fn workspace_dependencies(root: &Table) -> Table {
    find(root, &["workspace", "dependencies"])
        .and_then(Value::as_table)
        .cloned()
        .unwrap_or_default()
}

/// One dependency section, together with the same section of every [target.*] table.
fn dependencies(manifest: &Table, section: &str) -> Table {
    let mut tables = vec![manifest.get(section)];
    if let Some(targets) = manifest.get("target").and_then(Value::as_table) {
        tables.extend(targets.values().map(|target| target.get(section)));
    }

    let mut all = Table::new();
    for table in tables.into_iter().flatten().filter_map(Value::as_table) {
        all.extend(table.clone());
    }
    all
}

/// The folder names of all path dependencies, also of those that the root Cargo.toml defines.
fn path_dependencies(root: &Table, manifest: &Table, section: &str) -> BTreeSet<String> {
    let shared = workspace_dependencies(root);
    let mut names = BTreeSet::new();
    for (key, dependency) in dependencies(manifest, section) {
        let definition = if is_inherited(&dependency) {
            shared.get(&key)
        } else {
            Some(&dependency)
        };
        let path = definition
            .and_then(|definition| definition.get("path"))
            .and_then(Value::as_str);
        if let Some(path) = path {
            names.insert(last_part(path).to_string());
        }
    }
    names
}

/// Inherited dependencies are left out: the root Cargo.toml has them already.
fn external_crates(used_in: &str, dependencies: Table) -> Vec<ExternalCrate> {
    dependencies
        .into_iter()
        .filter(|(_, dependency)| dependency.get("path").is_none() && !is_inherited(dependency))
        .map(|(key, dependency)| {
            let renamed_from = dependency.get("package").and_then(Value::as_str);
            ExternalCrate {
                name: renamed_from.unwrap_or(&key).to_string(),
                used_in: used_in.to_string(),
                key,
            }
        })
        .collect()
}

fn is_inherited(dependency: &Value) -> bool {
    dependency.get("workspace") == Some(&Value::from(true))
}

/// True when the line of this dependency in [workspace.dependencies] ends with a comment.
fn has_reason(root_text: &str, key: &str) -> bool {
    root_text
        .lines()
        .skip_while(|line| !line.starts_with("[workspace.dependencies]"))
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .filter(|line| dependency_key(line) == key)
        .any(|line| !comment_of(line).is_empty())
}

/// `toml = "1"`, `toml.version = "1"` and `"toml" = "1"` all have the key toml.
fn dependency_key(line: &str) -> &str {
    let end = line.find(['=', '.']).unwrap_or(0);
    line[..end].trim().trim_matches('"')
}

/// The text behind the first # that is not inside quotes.
fn comment_of(line: &str) -> &str {
    let mut in_quotes = false;
    for (position, letter) in line.char_indices() {
        match letter {
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => return line[position + 1..].trim(),
            _ => {}
        }
    }
    ""
}

// Values

fn check_value(manifest: &Table, path: &[&str], expected: Value, problems: &mut Vec<String>) {
    let found = find(manifest, path);
    if found != Some(&expected) {
        let name = path.join(".");
        let found = found.map_or("missing".to_string(), Value::to_string);
        problems.push(format!("Cargo.toml: {name} is {found}, not {expected}"));
    }
}

/// A lint is written as `name = "deny"` or as `name = { level = "deny", priority = 1 }`.
fn check_lint(root: &Table, tool: &str, lint: &str, level: &str, problems: &mut Vec<String>) {
    let found = find(root, &["workspace", "lints", tool, lint]);
    let found_level = found.and_then(|lint| lint.get("level")).or(found);
    if found_level != Some(&Value::from(level)) {
        problems.push(format!(
            "Cargo.toml: [workspace.lints.{tool}] has no {lint} = \"{level}\""
        ));
    }
}

fn find<'a>(manifest: &'a Table, path: &[&str]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    rest.iter()
        .try_fold(manifest.get(*first)?, |value, key| value.get(*key))
}

// Files

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_text(path: &str) -> String {
    fs::read_to_string(repo_root().join(path))
        .unwrap_or_else(|error| panic!("{path} cannot be read: {error}"))
}

fn read_manifest(path: &str) -> Table {
    read_text(path)
        .parse()
        .unwrap_or_else(|error| panic!("{path} is not valid TOML: {error}"))
}

fn last_part(path: &str) -> &str {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
}

fn assert_no_problems(problems: &[String]) {
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
