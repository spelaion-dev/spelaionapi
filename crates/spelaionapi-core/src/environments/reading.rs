//! Reading an environment's file: what it says, checked, or why it cannot be used and in which
//! line. No problem repeats a value: a secret may be written where a reference goes.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::Path;

use serde::Deserialize;
use spelaion_files::FileOf;
use spelaion_files::reference::ReferenceProblem;
use spelaion_files::vars;
use toml::Spanned;

use super::hosts_guard::HostRule;
use super::model::{ENVIRONMENT_SCHEMA_VERSION, Environment, KeyFile, SecretAt, Tls, Value};
use super::secret_values::check_reference;
use super::tls_files::{check_persons_file, check_tls};
use crate::collections::{is_variable_name, with_lf};
use crate::problem::{FileProblem, ProblemReason, check_version};

/// What an environment's file says that it cannot.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EnvironmentProblem {
    #[error("the name of a variable has letters, digits, `_`, `-` and `.`")]
    NotVariableName,
    /// The system's keychain may ignore case, and one would have the secret of the other.
    #[error("another variable has the same name, but for its case")]
    SameButCase,
    #[error("it is a text, `{{ secret = \"…\" }}` or `{{ secret_file = \"…\" }}`")]
    NotValue,
    #[error("{0}")]
    Reference(ReferenceProblem),
    /// What is in it is not repeated: it may be a part of a secret.
    #[error(
        "a `${{` starts neither `${{user.<name>}}` nor `${{env:<NAME>}}`: write `$$` for a `$`"
    )]
    NotReplaced,
    #[error("a host is written `host`, `host:port` or `*.domain`")]
    NotHost,
    #[error("the file of a certificate or of a key has a name")]
    NoFile,
    /// A pull could have it read anything of the person's.
    #[error("a team's authorities are beside the environment's file, or below")]
    FileOutside,
    #[error(
        "each person has their own: a team's file has one `${{user.<name>}}` or `${{env:<NAME>}}`, and nothing else"
    )]
    NotEachPersons,
    #[error("a client certificate needs its key, and a key its certificate")]
    HalfIdentity,
    #[error("a team's folder cannot turn off the verification of a server")]
    Unverified,
    #[error("a file here cannot be named agents.toml or tools.toml: SpelaionSSH reads them")]
    ReservedFile,
    #[error("the name of the file is not text")]
    NameNotText,
    #[error("it is a link: what is there may be outside the team's folder")]
    Link,
    /// Of a network profile.
    #[error("it is empty")]
    Blank,
    #[error("a port is a whole number from 1 to 65535")]
    NotPort,
    /// The command of a hop. Whoever can push would choose what runs in every computer.
    #[error("a team's file does not choose a program to run")]
    RunsAProgram,
}

/// A value an environment cannot have: its place in the file, and why.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}{problem}", place(.field))]
pub struct InvalidEnvironment {
    /// `variables.token`, or `hosts[2]` for the second one. Empty when it is the file itself.
    pub field: String,
    pub problem: EnvironmentProblem,
}

fn place(field: &str) -> String {
    match field {
        "" => String::new(),
        field => format!("`{field}`: "),
    }
}

pub(super) fn invalid(field: impl Into<String>, problem: EnvironmentProblem) -> ProblemReason {
    let field = field.into();
    ProblemReason::Environment(InvalidEnvironment { field, problem })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    schema_version: u32,
    name: Option<String>,
    description: Option<String>,
    env: Option<String>,
    tunnel: Option<String>,
    hosts: Option<Vec<String>>,
    tls: Option<Tls>,
    #[serde(default)]
    variables: BTreeMap<String, Spanned<toml::Value>>,
}

/// Reads an environment's text. `file` only names it in the problem.
pub(super) fn parse_environment(
    file: &Path,
    text: &str,
    of: FileOf,
) -> Result<Environment, FileProblem> {
    let text = &with_lf(text);
    check_version(file, text, ENVIRONMENT_SCHEMA_VERSION)?;
    let raw: Raw =
        toml::from_str(text).map_err(|error| FileProblem::from_toml(file, text, &error))?;
    let mut variables = BTreeMap::new();
    let mut spans = BTreeMap::new();
    for (name, value) in raw.variables {
        let span = value.span();
        let read = read_value(value.into_inner()).ok_or_else(|| {
            let reason = invalid(format!("variables.{name}"), EnvironmentProblem::NotValue);
            FileProblem::at(file, text, Some(span.clone()), reason)
        })?;
        spans.insert(format!("variables.{name}"), span);
        variables.insert(name, read);
    }
    let environment = Environment {
        schema_version: raw.schema_version,
        name: raw.name,
        description: raw.description,
        env: raw.env,
        tunnel: raw.tunnel,
        hosts: raw.hosts,
        tls: raw.tls,
        variables,
    };
    check(&environment, of).map_err(|InvalidEnvironment { field, problem }| {
        let span = spans.get(&field).cloned().or_else(|| find(text, &field));
        FileProblem::at(file, text, span, invalid(field, problem))
    })?;
    Ok(environment)
}

/// Where `field` is, or what has it: `hosts` for `hosts[2]`.
fn find(text: &str, field: &str) -> Option<Range<usize>> {
    let document = toml_edit::Document::parse(text).ok()?;
    let mut names = field.split(['.', '[']);
    let mut found = document.get(names.next()?)?;
    while let Some(inner) = names.next().and_then(|name| found.get(name)) {
        found = inner;
    }
    found.span()
}

fn read_value(value: toml::Value) -> Option<Value> {
    match value {
        toml::Value::String(text) => Some(Value::Text(text)),
        toml::Value::Table(mut table) => {
            let mut named = |name: &str| match table.remove(name) {
                Some(toml::Value::String(text)) => Some(text),
                Some(_) | None => None,
            };
            let found = match (named("secret"), named("secret_file")) {
                (Some(secret), None) => Value::Secret(SecretAt { secret }),
                (None, Some(secret_file)) => Value::KeyFile(KeyFile { secret_file }),
                (Some(_), Some(_)) | (None, None) => return None,
            };
            table.is_empty().then_some(found)
        }
        toml::Value::Integer(_)
        | toml::Value::Float(_)
        | toml::Value::Boolean(_)
        | toml::Value::Datetime(_)
        | toml::Value::Array(_) => None,
    }
}

/// Whether an environment that was not read from a file could be one.
pub(super) fn check_new(
    file: &Path,
    environment: &Environment,
    of: FileOf,
) -> Result<(), FileProblem> {
    check(environment, of).map_err(|InvalidEnvironment { field, problem }| {
        FileProblem::new(file, invalid(field, problem))
    })
}

fn check(environment: &Environment, of: FileOf) -> Result<(), InvalidEnvironment> {
    let wrong = |field: String, problem| Err(InvalidEnvironment { field, problem });
    if let Some(tunnel) = &environment.tunnel
        && vars::variables(tunnel).is_err()
    {
        return wrong("tunnel".into(), EnvironmentProblem::NotReplaced);
    }
    for (n, host) in environment.hosts.iter().flatten().enumerate() {
        let field = || format!("hosts[{}]", n + 1);
        match vars::variables(host) {
            Err(_) => return wrong(field(), EnvironmentProblem::NotReplaced),
            // What it says is known when they are replaced.
            Ok(found) if !found.is_empty() => {}
            Ok(_) if HostRule::read(&host.replace("$$", "$")).is_some() => {}
            Ok(_) => return wrong(field(), EnvironmentProblem::NotHost),
        }
    }
    if let Some(tls) = &environment.tls {
        check_tls(tls, of)?;
    }
    let mut names = BTreeSet::new();
    for (name, value) in &environment.variables {
        let field = || format!("variables.{name}");
        if !is_variable_name(name) {
            return wrong(field(), EnvironmentProblem::NotVariableName);
        }
        if !names.insert(name.to_ascii_lowercase()) {
            return wrong(field(), EnvironmentProblem::SameButCase);
        }
        match value {
            Value::Text(text) => {
                if vars::variables(text).is_err() {
                    return wrong(field(), EnvironmentProblem::NotReplaced);
                }
            }
            Value::Secret(at) => {
                if let Err(problem) = check_reference(&at.secret, of) {
                    return wrong(field(), EnvironmentProblem::Reference(problem));
                }
            }
            Value::KeyFile(at) => {
                if let Err(problem) = check_persons_file(&at.secret_file, of) {
                    return wrong(field(), problem);
                }
            }
        }
    }
    Ok(())
}
