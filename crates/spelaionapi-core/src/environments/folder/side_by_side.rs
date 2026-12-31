//! Environments beside each other: what each one has for every variable, to see which one lacks
//! it. A secret is there or it is missing: what it is worth never leaves here.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;

use spelaion_files::keychain::{Keychain, KeychainError};
use spelaion_files::reference::{ReferenceIn, SecretSource, secret_source, shown_reference};
use spelaion_files::secret_reading::SecretSources;

use super::{EXTENSION, EnvironmentsFolder, OpenEnvironment};
use crate::collections::is_read;
use crate::environments::model::{SecretAt, Value};
use crate::environments::secret_values::{Shown, own_entry, references_in, shown};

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

/// A keychain that is asked nothing more once it has failed: one that is locked can ask the
/// person to unlock it each time.
pub(crate) struct UntilItFails<'a> {
    keychain: &'a dyn Keychain,
    failed: RefCell<Option<KeychainError>>,
}

impl<'a> UntilItFails<'a> {
    pub fn new(keychain: &'a dyn Keychain) -> Self {
        Self {
            keychain,
            failed: RefCell::new(None),
        }
    }

    fn has(&self, entry: &str) -> Result<bool, KeychainError> {
        if let Some(error) = &*self.failed.borrow() {
            return Err(match error {
                KeychainError::Failed { message, .. } => KeychainError::Failed {
                    entry: entry.to_owned(),
                    message: message.clone(),
                },
                KeychainError::Unavailable | KeychainError::NotKept { .. } => error.clone(),
            });
        }
        let told = if self.keychain.available() {
            self.keychain.get(entry)
        } else {
            Err(KeychainError::Unavailable)
        };
        if let Err(error) = &told {
            *self.failed.borrow_mut() = Some(error.clone());
        }
        Ok(told?.is_some())
    }
}

impl EnvironmentsFolder {
    /// What the environment `id` has for each variable. `None`: it is not there, or does not load.
    pub(crate) fn column(
        &self,
        id: &str,
        sources: &SecretSources,
        keychain: &UntilItFails<'_>,
    ) -> Option<Column> {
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
        Some(column(&environment, sources, keychain))
    }
}

fn column(
    environment: &OpenEnvironment,
    sources: &SecretSources,
    keychain: &UntilItFails<'_>,
) -> Column {
    let file = references_in(environment.folder(), environment.of());
    let cell = |name: &String, value: &Value| match value {
        Value::Text(_) => Cell::Worth(shown(Some(environment), name, sources)),
        Value::Secret(at) => secret_cell(environment, &file, name, at, (sources, keychain)),
    };
    let variables = environment.says.variables.iter();
    Column {
        id: environment.id.clone(),
        cells: variables
            .map(|(name, value)| (name.clone(), cell(name, value)))
            .collect(),
    }
}

fn secret_cell(
    environment: &OpenEnvironment,
    file: &io::Result<ReferenceIn>,
    name: &str,
    SecretAt { secret }: &SecretAt,
    (sources, keychain): (&SecretSources, &UntilItFails<'_>),
) -> Cell {
    let file = match file {
        Ok(file) => file,
        Err(error) => return Cell::NotKnown(error.to_string()),
    };
    let there = |is_there: bool| if is_there { Cell::Kept } else { Cell::Missing };
    match secret_source(secret, file, &own_entry(file, &environment.id, name)) {
        Ok(SecretSource::Keychain { entry }) => match keychain.has(&entry) {
            Ok(is_there) => there(is_there),
            Err(error) => Cell::NotKnown(error.to_string()),
        },
        Ok(SecretSource::Prompt) => Cell::Asked,
        Ok(SecretSource::Env { variable }) => there((sources.environment)(&variable).is_some()),
        Ok(SecretSource::OnePassword { .. } | SecretSource::Command { .. }) => Cell::Elsewhere {
            reference: shown_reference(secret).to_owned(),
        },
        // Its file does not load with one of these.
        Err(problem) => Cell::NotKnown(problem.to_string()),
    }
}
