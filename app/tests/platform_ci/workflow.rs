//! The workflow: one job named ci, its steps in their order, and what no workflow may do.

use saphyr::YamlOwned;

use crate::expression::Event;
use crate::planted::{Checked, assert_no_problems};
use crate::yaml::{
    Workflow, all_behind, all_words, all_workflows, at, ci_workflow, commands_of, keys_of, text_at,
};

/// The words of make in the order of the steps, each with the name of its step.
const STEPS: [(&str, &str); 15] = [
    ("Commits and files", "ci-commits"),
    ("Guard files", "ci-guards"),
    ("Image", "ci-image"),
    ("Format", "ci-format"),
    ("Leaks", "ci-leaks"),
    ("Packages", "ci-audit"),
    ("Lint", "lint"),
    ("Build", "build"),
    ("Test database", "test-db"),
    ("Unit tests", "ci-unit"),
    ("Integration tests", "ci-integration"),
    ("Smoke tests", "ci-smoke"),
    ("End to end tests", "ci-e2e"),
    ("Coverage", "ci-coverage"),
    ("Tests of the blueprint tools", "ci-blueprint"),
];

const PULL_REQUEST: Event = Event {
    name: "pull_request",
    pull_request: "7",
    branch: "feature/a",
    run_id: "1001",
};
const PUSH: Event = Event {
    name: "push",
    pull_request: "",
    branch: "dev",
    run_id: "1002",
};
const PUSH_TO_MAIN: Event = Event {
    branch: "main",
    ..PUSH
};
const BY_HAND: Event = Event {
    name: "workflow_dispatch",
    pull_request: "",
    branch: "dev",
    run_id: "1003",
};

/// All commands of the job ci.
fn commands(workflow: &Workflow) -> Checked<Vec<&str>> {
    Ok(workflow.steps()?.iter().flat_map(commands_of).collect())
}

#[test]
fn one_workflow_has_one_job_named_ci() -> Checked {
    let ci = ci_workflow()?;
    let names: Vec<&str> = ci.jobs()?.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["ci"], "the jobs of {}", ci.file);
    assert_eq!(text_at(ci.job()?, &["runs-on"]), Some("ubuntu-24.04"));

    for workflow in all_workflows()? {
        if workflow.file == ci.file {
            continue;
        }
        for (key, job) in workflow.jobs()? {
            let name = text_at(job, &["name"]).unwrap_or(key);
            // A name with an expression can become `ci` too.
            assert!(
                key != "ci" && name != "ci" && !name.contains("${{"),
                "{} has a second job ci: {key}, {name}",
                workflow.file
            );
        }
    }
    Ok(())
}

/// A run by hand must not stand in for the check of a pull request.
#[test]
fn run_by_hand_has_another_name() -> Checked {
    let ci = ci_workflow()?;
    let name = text_at(ci.job()?, &["name"]).ok_or("the job ci has no name")?;
    for (event, expected) in [(PULL_REQUEST, "ci"), (PUSH, "ci"), (BY_HAND, "ci by hand")] {
        assert_eq!(event.fill_in(name)?, expected, "the name on {}", event.name);
    }
    Ok(())
}

/// Nothing switches the job off, spreads it out or takes it to another place.
#[test]
fn job_has_only_plain_settings() -> Checked {
    let ci = ci_workflow()?;
    let allowed = [
        "name",
        "runs-on",
        "permissions",
        "concurrency",
        "timeout-minutes",
        "defaults",
        "env",
        "steps",
    ];
    for key in keys_of(ci.job()?) {
        assert!(allowed.contains(&key), "the job ci has the setting {key}");
    }
    // With another folder make would take the Makefile that lies there.
    for defaults in all_behind(&ci.yaml, "defaults") {
        assert_eq!(keys_of(defaults), ["run"], "defaults of ci.yml");
        let run = at(defaults, &["run"]).ok_or("defaults has no run")?;
        assert_eq!(keys_of(run), ["shell"], "defaults.run of ci.yml");
    }
    Ok(())
}

#[test]
fn new_push_stops_only_the_older_run_of_its_pull_request() -> Checked {
    let ci = ci_workflow()?;
    // With one job it is the same for the workflow and for the job, but only one may have it.
    let all = all_behind(&ci.yaml, "concurrency");
    let [concurrency] = all[..] else {
        return Err(format!("ci.yml has {} concurrency, not one", all.len()));
    };
    let group = text_at(concurrency, &["group"]).ok_or("concurrency has no group")?;
    let first = PULL_REQUEST.fill_in(group)?;

    let next_push = Event {
        run_id: "2001",
        ..PULL_REQUEST
    };
    assert_eq!(next_push.fill_in(group)?, first, "the same pull request");
    // Two people can use the same name for a branch.
    let other = Event {
        pull_request: "8",
        run_id: "2002",
        ..PULL_REQUEST
    };
    assert_ne!(other.fill_in(group)?, first, "another pull request");

    for event in [PUSH, PUSH_TO_MAIN, BY_HAND] {
        let next = Event {
            run_id: "2003",
            ..event
        };
        assert_ne!(
            event.fill_in(group)?,
            next.fill_in(group)?,
            "two runs of {} on {} share a group",
            event.name,
            event.branch
        );
    }

    let cancel = at(concurrency, &["cancel-in-progress"]);
    let is_on = match cancel.and_then(YamlOwned::as_str) {
        Some(text) => PULL_REQUEST.fill_in(text)? == "true",
        None => cancel.and_then(YamlOwned::as_bool) == Some(true),
    };
    assert!(is_on, "the older run is not stopped");
    Ok(())
}

#[test]
fn steps_stand_in_their_order_with_their_names() -> Checked {
    let ci = ci_workflow()?;
    let mut steps = Vec::new();
    for (index, step) in ci.steps()?.iter().enumerate() {
        let name = text_at(step, &["name"])
            .ok_or_else(|| format!("step {} of ci.yml has no name", index + 1))?;
        for command in commands_of(step) {
            steps.push((name, command.rsplit(' ').next().unwrap_or(command)));
        }
    }
    // A later task may add a step of its own.
    steps.retain(|(_, word)| STEPS.iter().any(|(_, known)| known == word));
    assert_eq!(steps, STEPS, "the names and the words of make");
    Ok(())
}

/// Two words in one step look like one check, and the second one does not run after a fault.
#[test]
fn every_word_of_make_has_a_step_of_its_own() -> Checked {
    let ci = ci_workflow()?;
    let mut problems = Vec::new();
    for (index, step) in ci.steps()?.iter().enumerate().skip(1) {
        let commands = commands_of(step);
        if commands.len() != 1 {
            problems.push(format!("step {} runs {commands:?}", index + 1));
        }
    }
    assert_no_problems(&ci.file, &problems);
    Ok(())
}

/// No text of others and no `|| true` can stand in a line that is only one word of make.
#[test]
fn workflow_calls_only_words_of_make() -> Checked {
    let ci = ci_workflow()?;
    let mut problems = Vec::new();
    for command in commands(&ci)? {
        let word = command.strip_prefix("make -f Makefile ");
        let is_plain =
            |letter: char| letter.is_ascii_lowercase() || letter.is_ascii_digit() || letter == '-';
        if !word
            .is_some_and(|word| word.chars().all(is_plain) && word.starts_with(char::is_alphabetic))
        {
            problems.push(format!("not `make -f Makefile <word>`: {command}"));
        }
    }
    assert_no_problems(&ci.file, &problems);
    Ok(())
}

/// One run shows every fault, but a run that was stopped ends.
#[test]
fn every_step_after_the_checkout_runs_after_a_fault() -> Checked {
    let ci = ci_workflow()?;
    let mut problems = Vec::new();
    for (index, step) in ci.steps()?.iter().enumerate() {
        let condition = text_at(step, &["if"]).map(|text| {
            let text = text.trim();
            let inner = text.strip_prefix("${{").and_then(|t| t.strip_suffix("}}"));
            inner.unwrap_or(text).trim()
        });
        let expected = if index == 0 {
            None
        } else {
            Some("!cancelled()")
        };
        let has_if = keys_of(step).contains(&"if");
        if condition != expected || has_if != expected.is_some() {
            problems.push(format!("step {} has the if {condition:?}", index + 1));
        }
        for key in keys_of(step) {
            let allowed: &[&str] = if index == 0 {
                &["name", "uses", "with"]
            } else {
                &["name", "if", "env", "shell", "run"]
            };
            if !allowed.contains(&key) {
                problems.push(format!("step {} has the setting {key}", index + 1));
            }
        }
    }
    assert_no_problems(&ci.file, &problems);
    Ok(())
}

#[test]
fn checkout_comes_first_with_the_whole_history() -> Checked {
    let ci = ci_workflow()?;
    let first = ci.steps()?.first().ok_or("the job ci has no steps")?;
    let action = text_at(first, &["uses"]).unwrap_or_default();
    assert!(
        action.starts_with("actions/checkout@"),
        "the first step is no checkout: {action:?}"
    );
    let with = at(first, &["with"]).ok_or("the checkout has no settings")?;
    let mut keys = keys_of(with);
    keys.sort();
    // No other branch or repository than the one of the run.
    assert_eq!(keys, ["fetch-depth", "persist-credentials"]);
    let depth = at(with, &["fetch-depth"]).and_then(YamlOwned::as_integer);
    assert_eq!(depth, Some(0), "fetch-depth");
    Ok(())
}

/// On a pull request HEAD is the test merge of GitHub, so the check ends at its second parent.
#[test]
fn commits_of_a_pull_request_end_at_its_branch() -> Checked {
    let ci = ci_workflow()?;
    let step = ci.step_of("ci-commits")?;
    let end = [step, ci.job()?, &ci.yaml]
        .iter()
        .find_map(|place| text_at(place, &["env", "CI_END"]))
        .ok_or("ci.yml sets no CI_END for the step ci-commits")?;
    assert_eq!(PULL_REQUEST.fill_in(end)?, "HEAD^2", "on a pull request");
    for event in [PUSH, BY_HAND] {
        // Without a value the script takes HEAD by itself.
        let end = event.fill_in(end)?;
        assert!(["HEAD", ""].contains(&&*end), "{}: {end}", event.name);
    }
    Ok(())
}

/// One variable can switch a check off: with `MAKEFLAGS: -n` make runs nothing, with
/// `SHELLOPTS: noexec` bash does not.
#[test]
fn only_variable_is_the_end_of_the_commits() -> Checked {
    let ci = ci_workflow()?;
    for env in all_behind(&ci.yaml, "env") {
        assert_eq!(keys_of(env), ["CI_END"], "the variables of an env: {env:?}");
    }
    Ok(())
}

/// The title of a pull request can hold a command.
#[test]
fn no_workflow_writes_an_expression_into_a_shell_line() -> Checked {
    let mut problems = Vec::new();
    for workflow in all_workflows()? {
        for run in all_behind(&workflow.yaml, "run") {
            if let Some(text) = run.as_str().filter(|text| text.contains("${{")) {
                problems.push(format!("{} runs {text}", workflow.file));
            }
        }
    }
    assert_no_problems(".github/workflows", &problems);
    Ok(())
}

#[test]
fn no_workflow_uses_a_secret_or_a_dangerous_start() -> Checked {
    let mut problems = Vec::new();
    for workflow in all_workflows()? {
        for word in all_words(&workflow.yaml) {
            // The name of a step may speak of secrets, an expression may not read one.
            let reads_a_secret =
                word == "secrets" || (word.contains("${{") && word.contains("secrets"));
            if reads_a_secret || ["pull_request_target", "workflow_run"].contains(&word) {
                problems.push(format!("{} has {word}", workflow.file));
            }
        }
    }
    assert_no_problems(".github/workflows", &problems);
    Ok(())
}

#[test]
fn no_workflow_keeps_a_cache() -> Checked {
    for workflow in all_workflows()? {
        let words = all_words(&workflow.yaml);
        let cache = words.iter().find(|word| word.contains("cache"));
        assert_eq!(cache, None, "{} keeps a cache", workflow.file);
    }
    Ok(())
}
