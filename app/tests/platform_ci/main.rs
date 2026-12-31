//! The CI: `.github/workflows/ci.yml`, the scripts in `scripts/make/ci/` and what they need.
//! This file holds the original cases of the old repositories under the names of the plan.
//! Each module beside it holds the new tests of one part.

mod audit;
mod commits;
mod coverage;
mod files;
mod guards;
mod leaks;
mod makefile;
mod planted;
mod test_run;
mod workflow;
mod yaml;

use saphyr::YamlOwned;

use files::{hides_a_failure, is_hex};
use planted::{Checked, Planted, assert_no_problems, read_repo_text};
use yaml::{Workflow, all_words, all_workflows, at, ci_workflow, keys_of, text_at};

/// The workflow starts on each pull request and each push to dev and main, without a filter.
#[track_caller]
fn assert_starts_on_dev_and_main(workflow: &Workflow) {
    for start in ["pull_request", "push"] {
        let limits = at(&workflow.yaml, &["on", start]);
        assert_eq!(limits.map(keys_of), Some(vec!["branches"]), "{start}");
        let list = limits.and_then(|limits| at(limits, &["branches"])?.as_sequence());
        let list = list.into_iter().flatten();
        let mut names: Vec<&str> = list.filter_map(YamlOwned::as_str).collect();
        names.sort();
        assert_eq!(names, ["dev", "main"], "the branches of {start}");
    }
}

fn check_leaks_step() -> Checked {
    let ci = ci_workflow()?;
    assert_starts_on_dev_and_main(&ci);
    ci.step_of("ci-leaks")?;
    let depth = at(&ci.steps()?[0], &["with", "fetch-depth"]);
    let depth = depth.and_then(YamlOwned::as_integer);
    assert_eq!(depth, Some(0), "fetch-depth 0 is the whole history");
    Ok(())
}

/// The settings of gitleaks hold the default rules and nothing else.
fn check_default_rules() -> Checked {
    let config: toml::Table = read_repo_text(".gitleaks.toml")?
        .parse()
        .map_err(|error| format!(".gitleaks.toml is not valid TOML: {error}"))?;
    let only_default = toml::toml! {
        [extend]
        useDefault = true
    };
    assert_eq!(config, only_default, ".gitleaks.toml");
    Ok(())
}

// platform/test/repo-safety.test.ts

#[test]
fn secret_safety_rules_runs_gitleaks_on_every_pull_request_and_push_to_dev_and_main() -> Checked {
    check_leaks_step()
}

#[test]
fn secret_safety_rules_has_a_gitleaks_config_that_keeps_the_default_rules() -> Checked {
    check_default_rules()
}

/// Adapted: no path has an exception, so the file holds nothing but the default rules.
#[test]
fn secret_safety_rules_allowlists_only_the_dev_password_hashes_in_rabbitmq_definitions_json()
-> Checked {
    check_default_rules()
}

// platform/test/service-ci-workflow.test.ts

#[test]
fn service_ci_yml_check_job_never_keeps_the_checkout_credentials() -> Checked {
    let mut checkouts = 0;
    for workflow in all_workflows()? {
        for step in workflow.steps_and_jobs()? {
            let action = text_at(step, &["uses"]).unwrap_or_default();
            if action.starts_with("actions/checkout@") {
                checkouts += 1;
                let keeps = at(step, &["with", "persist-credentials"]);
                let keeps = keeps.and_then(YamlOwned::as_bool);
                assert_eq!(keeps, Some(false), "persist-credentials: {}", workflow.file);
            }
        }
    }
    assert!(checkouts > 0, "no workflow checks out the repository");
    Ok(())
}

/// Adapted: cargo audit knows no levels, so every advisory and every warning is red.
#[test]
fn service_ci_yml_check_job_fails_on_a_moderate_audit_advisory() -> Checked {
    ci_workflow()?.step_of("ci-audit")?;
    audit::check("audit")
}

#[test]
fn service_ci_yml_check_job_writes_the_coverage_table_to_the_step_summary() -> Checked {
    ci_workflow()?.step_of("ci-coverage")?;
    let planted = Planted::new("coverage-summary")?;
    planted.write("app/Cargo.toml", "")?;
    planted.write("app/src/lib.rs", "fn start() {}\n")?;
    planted.stand_in(
        "make",
        "#!/bin/sh\necho 'TOTAL 9 0 91.00% 9 0 92.00% 9 0 93.00%'\n",
    )?;
    let run = planted.run_script("ci-coverage.sh", &[])?;
    assert_eq!(run.code, Some(0), "{}", run.text);
    let header = "| Crate | Lines | Limit | Result |";
    assert!(
        run.summary.lines().any(|line| line == header),
        "the summary has no line {header}: {}",
        run.summary
    );
    Ok(())
}

// platform/test/unit-workflow.test.ts

#[test]
fn unit_yml_starts_on_every_pull_request_on_a_push_to_dev_and_by_hand() -> Checked {
    let ci = ci_workflow()?;
    let on = at(&ci.yaml, &["on"]).ok_or("ci.yml has no on")?;
    let mut starts = keys_of(on);
    starts.sort();
    assert_eq!(starts, ["pull_request", "push", "workflow_dispatch"]);
    let by_hand = at(on, &["workflow_dispatch"]);
    assert!(
        by_hand.is_some_and(YamlOwned::is_null),
        "workflow_dispatch has settings: {by_hand:?}"
    );
    assert!(at(ci.job()?, &["if"]).is_none(), "the job ci has an if");
    Ok(())
}

#[test]
fn unit_yml_only_reads_the_repo() -> Checked {
    for workflow in all_workflows()? {
        for (name, job) in workflow.jobs()? {
            // The rights of a job take the place of those of its workflow.
            let what = format!("{}, job {name}", workflow.file);
            let rights = at(job, &["permissions"])
                .or(at(&workflow.yaml, &["permissions"]))
                .ok_or_else(|| format!("{what}: no permissions"))?;
            assert_eq!(keys_of(rights), ["contents"], "{what}");
            assert_eq!(text_at(rights, &["contents"]), Some("read"), "{what}");
        }
    }
    Ok(())
}

/// Adapted: there is one machine.
#[test]
fn unit_yml_uses_bash_on_both_machines_and_has_a_time_limit() -> Checked {
    let ci = ci_workflow()?;
    let job = ci.job()?;
    let default = ["defaults", "run", "shell"];
    let default = text_at(job, &default).or_else(|| text_at(&ci.yaml, &default));
    for (index, step) in ci.steps()?.iter().enumerate().skip(1) {
        let shell = text_at(step, &["shell"]).or(default);
        assert_eq!(shell, Some("bash"), "the shell of step {}", index + 1);
    }
    let limit = at(job, &["timeout-minutes"]).and_then(YamlOwned::as_integer);
    assert_eq!(limit, Some(20), "timeout-minutes");
    Ok(())
}

#[test]
fn unit_yml_never_ignores_a_failure() -> Checked {
    let mut problems = Vec::new();
    for workflow in all_workflows()? {
        for word in all_words(&workflow.yaml) {
            if word == "continue-on-error" || word.lines().any(hides_a_failure) {
                problems.push(format!("{}: {word}", workflow.file));
            }
        }
    }
    assert_no_problems(".github/workflows", &problems);
    Ok(())
}

// service-template/test/ci.test.ts

#[test]
fn ci_yml_runs_on_pull_requests_on_pushes_to_dev_and_main_and_by_hand() -> Checked {
    let ci = ci_workflow()?;
    assert_starts_on_dev_and_main(&ci);
    let by_hand = at(&ci.yaml, &["on", "workflow_dispatch"]);
    assert!(by_hand.is_some(), "no start by hand");
    Ok(())
}

/// Adapted: clippy refuses `unwrap()` and every warning is an error.
#[test]
fn the_scripts_service_ci_calls_forbids_any_and_non_null_assertions() -> Checked {
    let manifest: toml::Table = read_repo_text("Cargo.toml")?
        .parse()
        .map_err(|error| format!("Cargo.toml is not valid TOML: {error}"))?;
    let unwrap_used = ["lints", "clippy", "unwrap_used"]
        .iter()
        .try_fold(&manifest["workspace"], |value, key| value.get(key));
    let level = unwrap_used.and_then(toml::Value::as_str);
    assert_eq!(level, Some("deny"), "unwrap_used in Cargo.toml");

    ci_workflow()?.step_of("lint")?;
    makefile::check_lint("lint-warnings")
}

// service-template/test/secrets.test.ts

#[test]
fn secret_safety_git_ignores() -> Checked {
    let ignored = read_repo_text(".gitignore")?;
    for rule in [".env", "secrets/", "*.pem"] {
        assert!(
            ignored.lines().any(|line| line == rule),
            ".gitignore has no line {rule}"
        );
    }
    Ok(())
}

#[test]
fn secret_safety_runs_gitleaks_on_every_pull_request() -> Checked {
    check_leaks_step()?;
    leaks::check_call("leaks-every-pull-request")
}

// The new test of the plan

#[test]
fn actions_are_pinned_by_commit() -> Checked {
    let mut problems = Vec::new();
    let mut count = 0;
    for workflow in all_workflows()? {
        let steps = workflow.steps_and_jobs()?;
        let actions = steps.iter().filter_map(|step| text_at(step, &["uses"]));
        let actions: Vec<&str> = actions.collect();
        for action in &actions {
            count += 1;
            let commit = action.rsplit_once('@').map_or("", |(_, commit)| commit);
            if !is_hex(commit, 40) {
                problems.push(format!("{action} has no commit of 40 digits"));
            }
            let has_version = |line: &str| {
                let line = line.trim_start_matches([' ', '-']);
                line.strip_prefix(&format!("uses: {action} # v"))
                    .is_some_and(|version| version.starts_with(|c: char| c.is_ascii_digit()))
            };
            let uses = actions.iter().filter(|other| *other == action).count();
            let versions = workflow
                .text
                .lines()
                .filter(|line| has_version(line))
                .count();
            if versions != uses {
                problems.push(format!(
                    "{action} is used {uses} times and has {versions} comments with a version"
                ));
            }
        }
    }
    assert!(count > 0, "no workflow uses an action");
    assert_no_problems(".github/workflows", &problems);
    Ok(())
}
