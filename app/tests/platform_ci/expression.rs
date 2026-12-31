//! Works out the few expressions of a workflow, such as
//! `${{ github.event_name == 'pull_request' && 'HEAD^2' || 'HEAD' }}`.
//! It knows `==`, `!=`, `&&` and `||`, no brackets and no functions.

use crate::planted::Checked;

/// One start of the workflow, with what GitHub tells about it.
pub struct Event {
    pub name: &'static str,
    /// The number of the pull request, or nothing.
    pub pull_request: &'static str,
    pub branch: &'static str,
    pub run_id: &'static str,
}

impl Event {
    fn value_of(&self, name: &str) -> Checked<String> {
        let is_pull_request = !self.pull_request.is_empty();
        let value = match name {
            "github.event_name" => self.name.to_string(),
            "github.event.pull_request.number" | "github.event.number" => {
                self.pull_request.to_string()
            }
            "github.ref" if is_pull_request => format!("refs/pull/{}/merge", self.pull_request),
            "github.ref" => format!("refs/heads/{}", self.branch),
            "github.head_ref" if is_pull_request => self.branch.to_string(),
            "github.head_ref" => String::new(),
            "github.run_id" => self.run_id.to_string(),
            "github.workflow" => "ci".to_string(),
            "github.repository" => "owner/planted".to_string(),
            "github.sha" => "HEAD".to_string(),
            _ => return Err(format!("this test does not know {name}")),
        };
        Ok(value)
    }

    /// The text with each `${{ ... }}` replaced by its value.
    pub fn fill_in(&self, text: &str) -> Checked<String> {
        let mut filled = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once("${{") {
            let (expression, after) = after
                .split_once("}}")
                .ok_or_else(|| format!("an expression has no end: {text}"))?;
            filled += before;
            filled += &self.either(expression)?;
            rest = after;
        }
        Ok(filled + rest)
    }

    /// `a || b`: the first value that counts as true, or else the last one.
    fn either(&self, expression: &str) -> Checked<String> {
        let mut value = String::new();
        for part in expression.split("||") {
            value = self.both(part)?;
            if is_true(&value) {
                break;
            }
        }
        Ok(value)
    }

    /// `a && b`: the first value that does not count as true, or else the last one.
    fn both(&self, expression: &str) -> Checked<String> {
        let mut value = String::new();
        for part in expression.split("&&") {
            value = self.compare(part)?;
            if !is_true(&value) {
                break;
            }
        }
        Ok(value)
    }

    fn compare(&self, expression: &str) -> Checked<String> {
        if let Some((left, right)) = expression.split_once("==") {
            Ok((self.single(left)? == self.single(right)?).to_string())
        } else if let Some((left, right)) = expression.split_once("!=") {
            Ok((self.single(left)? != self.single(right)?).to_string())
        } else {
            self.single(expression)
        }
    }

    fn single(&self, expression: &str) -> Checked<String> {
        let word = expression.trim();
        let quoted = word
            .strip_prefix('\'')
            .and_then(|word| word.strip_suffix('\''));
        match quoted {
            Some(text) => Ok(text.to_string()),
            None => self.value_of(word),
        }
    }
}

fn is_true(value: &str) -> bool {
    !value.is_empty() && value != "false"
}
