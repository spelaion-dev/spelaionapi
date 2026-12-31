//! Environments beside each other: what each one has for every variable, to see which one lacks
//! it. A secret is there or it is missing: what it is worth never leaves here.

use std::collections::BTreeMap;
use std::io;

use spelaion_files::keychain::KeychainError;
use spelaion_files::reference::{ReferenceIn, SecretSource, secret_source, shown_reference};
use spelaion_files::secret_reading::SecretSources;

use super::{EXTENSION, EnvironmentsFolder, OpenEnvironment};
use crate::collections::is_read;
use crate::environments::model::{KeyFile, SecretAt, Value};
use crate::environments::secret_values::{
    Shown, ValueError, expanded, own_entry, references_in, shown,
};
use crate::environments::tls_files::{TlsFileProblem, key_is_there};

/// An environment beside others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// The environment's.
    pub id: String,
    /// What it has, by the variable's name.
    pub cells: BTreeMap<String, Cell>,
}

/// What an environment has for a variable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    /// A text, as it can be shown.
    Worth(Shown),
    /// Its secret is where the file says.
    Kept,
    /// Nothing is there.
    Missing,
    /// The person types it before each send.
    Asked,
    /// A program gives it. None is started to look.
    Elsewhere { reference: String },
    /// The keychain, or the folder that its entries are named by, did not answer.
    NotKnown(String),
}

impl EnvironmentsFolder {
    /// What the environment `id` has for each variable. `None`: it is not there, or does not load.
    pub fn column(&self, id: &str, sources: &SecretSources) -> Option<Column> {
        if !is_read(id) || self.link().is_some() {
            return None;
        }
        let name = format!("{id}{EXTENSION}");
        let says = self.read_file(&self.all().join(&name), &name).ok()?;
        // Not to send in it: one whose type does not load can be looked at too.
        let environment = OpenEnvironment {
            from: self.clone(),
            id: id.to_owned(),
            says,
            kind: None,
            teams_type: None,
        };
        Some(column(&environment, sources))
    }
}

fn column(environment: &OpenEnvironment, sources: &SecretSources) -> Column {
    let file = references_in(environment.folder(), environment.of());
    let cell = |name: &String, value: &Value| match value {
        Value::Text(_) => Cell::Worth(shown(Some(environment), name, sources)),
        Value::Secret(at) => secret_cell(environment, &file, name, at, sources),
        Value::KeyFile(at) => key_cell(environment, name, at, sources),
    };
    let variables = environment.says.variables.iter();
    Column {
        id: environment.id.clone(),
        cells: variables
            .map(|(name, value)| (name.clone(), cell(name, value)))
            .collect(),
    }
}

/// Whether the file of a key is there. It is not opened.
fn key_cell(
    environment: &OpenEnvironment,
    name: &str,
    KeyFile { secret_file }: &KeyFile,
    sources: &SecretSources,
) -> Cell {
    let file = match expanded(name, secret_file, environment.personal(), sources) {
        Ok(file) => file,
        Err(ValueError::Missing { .. }) => return Cell::Missing,
        Err(problem) => return Cell::NotKnown(problem.to_string()),
    };
    match key_is_there(environment, &file) {
        Ok(()) => Cell::Kept,
        Err(TlsFileProblem::NotThere) => Cell::Missing,
        Err(problem) => Cell::NotKnown(problem.to_string()),
    }
}

fn secret_cell(
    environment: &OpenEnvironment,
    file: &io::Result<ReferenceIn>,
    name: &str,
    SecretAt { secret }: &SecretAt,
    sources: &SecretSources,
) -> Cell {
    let file = match file {
        Ok(file) => file,
        Err(error) => return Cell::NotKnown(error.to_string()),
    };
    let there = |is_there: bool| if is_there { Cell::Kept } else { Cell::Missing };
    match secret_source(secret, file, &own_entry(file, &environment.id, name)) {
        Ok(SecretSource::Keychain { entry }) => {
            if !sources.keychain.available() {
                return Cell::NotKnown(KeychainError::Unavailable.to_string());
            }
            match sources.keychain.get(&entry) {
                Ok(secret) => there(secret.is_some()),
                Err(error) => Cell::NotKnown(error.to_string()),
            }
        }
        Ok(SecretSource::Prompt) => Cell::Asked,
        Ok(SecretSource::Env { variable }) => there((sources.environment)(&variable).is_some()),
        Ok(SecretSource::OnePassword { .. } | SecretSource::Command { .. }) => Cell::Elsewhere {
            reference: shown_reference(secret).to_owned(),
        },
        // Its file does not load with one of these.
        Err(problem) => Cell::NotKnown(problem.to_string()),
    }
}
