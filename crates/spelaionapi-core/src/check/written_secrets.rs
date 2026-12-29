//! The secrets that somebody wrote in a team's files, where everybody who has the repository can
//! read them. Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

use std::fs::File;
use std::io::{self, Read as _};
use std::path::Path;

use spelaion_files::is_hidden_char;

use super::{Finding, Severity};
use crate::collections::{Auth, FolderDefaults, Request, Row};
use crate::environments::{Environment, Value};
use crate::problem::{FileProblem, ProblemReason};
use crate::secrets::{Hiding, USER, by_shape, in_order, replaced};

/// A body as large as this is not written by hand.
const LARGEST: u64 = 16 * 1024 * 1024;

/// What a file of this product's is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ours {
    Requests,
    Environments,
}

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

/// `text`, which may have what a file says, as it can be shown: without what has the shape of a
/// secret, and with no line or color of its own, which a CI could take for a command.
pub(super) fn shown(text: &str) -> String {
    let found = in_order(by_shape(text).collect());
    let mut shown = String::new();
    for letter in replaced(text, &found, "…").chars() {
        if is_hidden_char(letter) || matches!(letter, '\u{2028}' | '\u{2029}') {
            shown.extend(letter.escape_default());
        } else {
            shown.push(letter);
        }
    }
    shown
}

pub(super) fn is_in_name(name: &str) -> bool {
    has_shape(name)
}

/// The names of what looks like a credential in a file that a body names. `None`: it is not a
/// text, and was not looked at. One that is too large is told by `in_file`.
pub(super) fn in_body_file(file: File) -> io::Result<Option<Vec<String>>> {
    let mut bytes = Vec::new();
    file.take(LARGEST + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LARGEST {
        return Ok(Some(Vec::new()));
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(None);
    };
    // `in_file` says those.
    let text = replaced(&text, &in_order(by_shape(&text).collect()), "");
    Ok(Some(told(|hiding| {
        hiding.text(&text);
    })))
}

/// Whether the password of `user`, of an address in an environment, is what each person has:
/// `${env:PASS}`.
fn is_each_persons(user: &str) -> bool {
    const VARIABLE: char = '\0';
    let mut own = String::new();
    let mut left = user;
    while let Some(at) = left.find("${") {
        let (before, after) = left.split_at(at);
        // `$$` is a `$`, and starts no variable.
        let Some(end) = after.find('}').filter(|_| !before.ends_with('$')) else {
            return false;
        };
        own.push_str(before);
        own.push(VARIABLE);
        left = &after[end + 1..];
    }
    own.push_str(left);
    let password = own.split_once(':').map_or(own.as_str(), |(_, after)| after);
    !password.is_empty() && password.chars().all(|letter| letter == VARIABLE)
}

pub(super) fn in_folder(says: &FolderDefaults) -> Vec<String> {
    told(|hiding| {
        hiding.rows(&mut without_shape(&says.headers));
        in_auth(says.auth.as_ref(), hiding);
    })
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
        in_auth(says.auth.as_ref(), hiding);
    })
}

/// In the addresses of who gives a token. Any other secret of `auth` written there does not load.
fn in_auth(auth: Option<&Auth>, hiding: &mut Hiding) {
    match auth {
        Some(Auth::Oauth2(oauth)) => {
            for address in oauth.addresses() {
                hiding.address(address);
            }
        }
        Some(Auth::None | Auth::Basic { .. } | Auth::Bearer { .. } | Auth::ApiKey { .. })
        | None => {}
    }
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
pub(super) fn in_file(file: &Path, ours: Option<Ours>) -> Vec<Finding> {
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
        let is_told = match ours {
            None => is_key,
            Some(Ours::Requests) => true,
            Some(Ours::Environments) => one.name != USER || !is_each_persons(&text[one.at.clone()]),
        };
        if !is_told {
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
