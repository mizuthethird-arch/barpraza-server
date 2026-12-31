//! Reads the workflow files as YAML.

use std::fs;

use saphyr::{LoadableYamlNode, YamlOwned};

use crate::planted::{Checked, read_repo_text, repo_root};

const FOLDER: &str = ".github/workflows";

pub struct Workflow {
    pub file: String,
    pub text: String,
    pub yaml: YamlOwned,
}

/// Every workflow of this repository.
pub fn all_workflows() -> Checked<Vec<Workflow>> {
    let entries = fs::read_dir(repo_root().join(FOLDER))
        .map_err(|_| format!("{FOLDER}/ci.yml is missing: there is no folder {FOLDER}"))?;
    let mut workflows = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("{FOLDER}: {error}"))?;
        workflows.push(read(&entry.file_name().to_string_lossy())?);
    }
    if workflows.is_empty() {
        return Err(format!("{FOLDER}/ci.yml is missing: the folder is empty"));
    }
    Ok(workflows)
}

pub fn ci_workflow() -> Checked<Workflow> {
    read("ci.yml")
}

fn read(name: &str) -> Checked<Workflow> {
    let file = format!("{FOLDER}/{name}");
    let text = read_repo_text(&file)?;
    let yaml = read_yaml(&file)?;
    Ok(Workflow { file, text, yaml })
}

/// Reads a YAML file of this repository.
pub fn read_yaml(file: &str) -> Checked<YamlOwned> {
    let documents = YamlOwned::load_from_str(&read_repo_text(file)?)
        .map_err(|error| format!("{file} is not valid YAML: {error}"))?;
    let [yaml] = <[YamlOwned; 1]>::try_from(documents)
        .map_err(|_| format!("{file} is not one YAML document"))?;
    Ok(yaml)
}

impl Workflow {
    /// The jobs with their names.
    pub fn jobs(&self) -> Checked<Vec<(&str, &YamlOwned)>> {
        let jobs = at(&self.yaml, &["jobs"]).and_then(YamlOwned::as_mapping);
        let jobs = jobs.ok_or_else(|| format!("{} has no jobs", self.file))?;
        Ok(jobs
            .iter()
            .filter_map(|(name, job)| Some((name.as_str()?, job)))
            .collect())
    }

    /// The job named ci.
    pub fn job(&self) -> Checked<&YamlOwned> {
        at(&self.yaml, &["jobs", "ci"]).ok_or_else(|| format!("{} has no job ci", self.file))
    }

    /// The steps of the job named ci.
    pub fn steps(&self) -> Checked<&Vec<YamlOwned>> {
        at(self.job()?, &["steps"])
            .and_then(YamlOwned::as_sequence)
            .ok_or_else(|| format!("the job ci of {} has no steps", self.file))
    }

    /// The step of the job ci that calls `make -f Makefile <word>`.
    pub fn step_of(&self, word: &str) -> Checked<&YamlOwned> {
        let call = format!("make -f Makefile {word}");
        self.steps()?
            .iter()
            .find(|step| commands_of(step).contains(&call.as_str()))
            .ok_or_else(|| format!("no step of {} runs: {call}", self.file))
    }

    /// The actions that the steps and jobs of this workflow use.
    pub fn actions(&self) -> Checked<Vec<&str>> {
        let mut actions = Vec::new();
        for (_, job) in self.jobs()? {
            let steps = at(job, &["steps"]).and_then(YamlOwned::as_sequence);
            actions.extend(text_at(job, &["uses"]));
            actions.extend(
                steps
                    .into_iter()
                    .flatten()
                    .filter_map(|step| text_at(step, &["uses"])),
            );
        }
        Ok(actions)
    }
}

/// The lines of the run of one step.
pub fn commands_of(step: &YamlOwned) -> Vec<&str> {
    let run = text_at(step, &["run"]).unwrap_or_default();
    let lines = run.lines().map(str::trim);
    lines.filter(|line| !line.is_empty()).collect()
}

/// The value behind several keys, one inside the other.
pub fn at<'a>(value: &'a YamlOwned, keys: &[&str]) -> Option<&'a YamlOwned> {
    keys.iter()
        .try_fold(value, |value, key| value.as_mapping_get(key))
}

pub fn text_at<'a>(value: &'a YamlOwned, keys: &[&str]) -> Option<&'a str> {
    at(value, keys).and_then(YamlOwned::as_str)
}

pub fn keys_of(value: &YamlOwned) -> Vec<&str> {
    let mapping = value.as_mapping().into_iter().flatten();
    mapping.filter_map(|(key, _)| key.as_str()).collect()
}

/// Every value that stands behind this key, at any depth.
pub fn all_behind<'a>(value: &'a YamlOwned, key: &str) -> Vec<&'a YamlOwned> {
    match value {
        YamlOwned::Mapping(mapping) => mapping
            .iter()
            .flat_map(|(name, value)| {
                let mut found = all_behind(value, key);
                if name.as_str() == Some(key) {
                    found.push(value);
                }
                found
            })
            .collect(),
        YamlOwned::Sequence(list) => list.iter().flat_map(|item| all_behind(item, key)).collect(),
        YamlOwned::Tagged(_, value) => all_behind(value, key),
        _ => Vec::new(),
    }
}

/// Every key and every text of a file, at any depth. Comments are not part of it.
pub fn all_words(value: &YamlOwned) -> Vec<&str> {
    match value {
        YamlOwned::Mapping(mapping) => mapping
            .iter()
            .flat_map(|(key, value)| [all_words(key), all_words(value)].concat())
            .collect(),
        YamlOwned::Sequence(list) => list.iter().flat_map(all_words).collect(),
        YamlOwned::Tagged(_, value) => all_words(value),
        _ => value.as_str().into_iter().collect(),
    }
}
