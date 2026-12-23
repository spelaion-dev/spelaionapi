//! The secrets that somebody wrote in a team's files, where everybody who has the repository can
//! read them. Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

use std::path::Path;

use super::{Finding, Severity};
use crate::collections::{FolderDefaults, Request, Row};
use crate::environments::{Environment, Value};
use crate::problem::{FileProblem, ProblemReason};
use crate::secrets::{Hiding, by_shape};

/// A body as large as this is not written by hand.
const LARGEST: u64 = 16 * 1024 * 1024;

/// The names of what looks like a credential for how it is called. What has the shape of one is
/// not here: `in_file` finds it, wherever it is.
fn told(hide: impl FnOnce(&mut Hiding)) -> Vec<String> {
    let mut hiding = Hiding::new("…");
    hide(&mut hiding);
    let mut names = hiding.hidden;
    // A secret with no name is told by how it starts, and that is not repeated.
    names.retain(|name| !name.ends_with('…'));
    names
}

/// The ones that `in_file` does not say already.
fn without_shape(rows: &[Row]) -> Vec<Row> {
    let has_none = |row: &&Row| !has_shape(row.value.as_deref().unwrap_or_default());
    rows.iter().filter(has_none).cloned().collect()
}

fn has_shape(value: &str) -> bool {
    by_shape(value).next().is_some()
}

pub(super) fn in_folder(says: &FolderDefaults) -> Vec<String> {
    told(|hiding| hiding.rows(&mut without_shape(&says.headers)))
}

pub(super) fn in_request(says: &Request) -> Vec<String> {
    told(|hiding| {
        hiding.address(&says.url);
        for (name, value) in &says.path {
            hiding.value(name, value);
        }
        hiding.rows(&mut without_shape(&says.query));
        hiding.rows(&mut without_shape(&says.headers));
        if let Some(body) = &says.body {
            hiding.body(&mut body.clone());
        }
    })
}

/// A text with a `${…}` is worth what each person has.
pub(super) fn in_environment(says: &Environment) -> Vec<String> {
    told(|hiding| {
        for (name, value) in &says.variables {
            match value {
                Value::Text(text) if text.is_empty() || text.contains("${") || has_shape(text) => {}
                Value::Text(text) => {
                    hiding.value(name, text);
                }
                Value::Secret(_) => {}
            }
        }
    })
}

/// What `file` has with the shape of a secret, in its comments too. In a file that is not
/// `ours`, a private key alone: the other products say what the rest of theirs can have.
pub(super) fn in_file(file: &Path, ours: bool) -> Vec<Finding> {
    let found = |severity, problem: FileProblem, message: &str| Finding {
        severity,
        file: problem.file,
        line: problem.line,
        column: problem.column,
        message: message.to_owned(),
    };
    let read = std::fs::metadata(file).and_then(|meta| {
        if meta.len() > LARGEST {
            return Ok(None);
        }
        std::fs::read(file).map(Some)
    });
    let bytes = match read {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            let problem = FileProblem::new(file, ProblemReason::Syntax);
            let message = "it is too large: whether it has a secret was not looked at";
            return vec![found(Severity::Warning, problem, message)];
        }
        Err(error) => {
            let problem = FileProblem::unreadable(file, &error);
            let message = problem.reason.to_string();
            return vec![found(Severity::Error, problem, &message)];
        }
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut all = Vec::new();
    for one in by_shape(&text) {
        let is_key = text[one.at.clone()].starts_with("-----BEGIN");
        if !ours && !is_key {
            continue;
        }
        let message = if is_key {
            "there is a private key here: whoever has the repository has it"
        } else {
            "this has the shape of a secret: whoever has the repository has it"
        };
        let problem = FileProblem::at(file, &text, Some(one.at), ProblemReason::Syntax);
        all.push(found(Severity::Error, problem, message));
    }
    all
}
