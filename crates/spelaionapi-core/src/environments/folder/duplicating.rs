//! Making a copy of an environment, in its own folder. Its secrets stay where they are unless the
//! person says that they go too: each environment has its own entries in the keychain, and one
//! never reads another's (ADR-002).

use std::collections::BTreeSet;

use spelaion_files::Secret;
use spelaion_files::keychain::{self, Keychain, KeychainError};
use spelaion_files::reference::ReferenceIn;
use spelaion_files::vars::{self, Variable};

use super::{ChangeError, EnvironmentsFolder};
use crate::collections::{SaveError, given, save_copy, written_name};
use crate::environments::model::{Environment, SecretAt, Value};
use crate::environments::reading::parse_environment;
use crate::environments::secret_values::{is_own, own_entry};
use crate::secrets::{places_in_text, places_in_variable, secrets_of};

/// What becomes of the secrets of an environment in its copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretsInCopy {
    /// The copy has the same variables, and each one is asked for the first time that it is used.
    Left,
    /// The ones that are in the keychain are there for the copy too, and what is written in the
    /// file is in the copy's.
    Copied,
}

/// An environment that is copied, as its file was when it was read.
struct Original {
    text: String,
    says: Environment,
    /// The variables that have an entry of their own in the keychain.
    own: BTreeSet<String>,
    /// The ones that have a secret written in the file.
    written: BTreeSet<String>,
}

impl EnvironmentsFolder {
    /// The variables of the environment `id` that have a secret which a copy could take with it:
    /// one that is in the keychain for them alone, or that is written in the file.
    pub fn secrets_to_copy(
        &self,
        id: &str,
        keychain: &dyn Keychain,
    ) -> Result<Vec<String>, ChangeError> {
        let original = self.original(id)?;
        let mut names = original.written;
        if !original.own.is_empty() && keychain.available() {
            let file = self.references()?;
            for name in original.own {
                let kept = keychain.get(&own_entry(&file, id, &name));
                if kept.map_err(ChangeError::SecretsNotKept)?.is_some() {
                    names.insert(name);
                }
            }
        }
        Ok(names.into_iter().collect())
    }

    /// Makes a copy of the environment `id`, called `name`, and says its id. It says the same:
    /// what asks before a send goes with it. All of it is made or, with an error, nothing.
    pub fn duplicate(
        &self,
        id: &str,
        name: &str,
        secrets: SecretsInCopy,
        keychain: &dyn Keychain,
    ) -> Result<String, ChangeError> {
        let name = given(name)?;
        let original = self.original(id)?;
        let mut now = original.says.clone();
        let mut own = original.own.clone();
        let comments = match secrets {
            SecretsInCopy::Copied => true,
            SecretsInCopy::Left => {
                for name in &original.written {
                    let secret = "keychain".to_owned();
                    let value = Value::Secret(SecretAt { secret });
                    now.variables.insert(name.clone(), value);
                    own.insert(name.clone());
                }
                let written = original.written_secrets();
                now.description = now.description.filter(|text| !may_tell(text, &written));
                !comments_in(&original.text).any(|text| may_tell(text, &written))
            }
        };
        let file = if own.is_empty() {
            None
        } else {
            Some(self.references()?)
        };
        let copy = self.id_for_copy(name, file.as_ref(), &own, keychain)?;
        now.name = written_name(name, &copy);

        let mut kept = Vec::new();
        let forget = |kept: Vec<String>| {
            for entry in kept {
                // As far as the keychain lets it: nothing was there before.
                let _ = keychain::forget(keychain, &entry, &[]);
            }
        };
        if let (SecretsInCopy::Copied, Some(file)) = (secrets, &file) {
            for name in &original.own {
                let (from, to) = (own_entry(file, id, name), own_entry(file, &copy, name));
                if let Err(error) = copy_entry(keychain, &from, to, &mut kept) {
                    forget(kept);
                    return Err(ChangeError::SecretsNotKept(error));
                }
            }
        }
        let like = comments.then_some(original.text.as_str());
        let path = self.file(&copy)?;
        let written = save_copy(&path, like, &now, self.new_file(), |text| {
            parse_environment(&path, text, self.of)
        });
        if let Err(error) = written {
            forget(kept);
            return Err(error.into());
        }
        self.tell(|trusted, folder| {
            trusted.copied_environment(folder, (id, &original.says), (&copy, &now));
        });
        Ok(copy)
    }

    fn original(&self, id: &str) -> Result<Original, ChangeError> {
        let file = self.file(id)?;
        let text = std::fs::read_to_string(&file).map_err(|source| match source.kind() {
            std::io::ErrorKind::NotFound => SaveError::Changed { file: file.clone() },
            _ => SaveError::Io {
                file: file.clone(),
                source,
            },
        })?;
        let says = parse_environment(&file, &text, self.of).map_err(SaveError::DoesNotLoad)?;
        let named = |is: &dyn Fn(&str, &Value) -> bool| {
            let variables = says.variables.iter();
            let found = variables.filter(|(name, value)| is(name, value));
            found.map(|(name, _)| name.clone()).collect()
        };
        Ok(Original {
            own: named(&|_, value| is_own(Some(value))),
            written: named(&|name, value| match value {
                Value::Text(text) => !places_in_variable(name, &left_to_each(text)).is_empty(),
                // Where one is, and not the secret.
                Value::Secret(_) | Value::KeyFile(_) => false,
            }),
            text,
            says,
        })
    }

    /// The first id that is free, and with nothing in the keychain for `own`: an entry that is
    /// there may be of an environment of another branch, and would go to the servers of this one.
    fn id_for_copy(
        &self,
        name: &str,
        file: Option<&ReferenceIn>,
        own: &BTreeSet<String>,
        keychain: &dyn Keychain,
    ) -> Result<String, ChangeError> {
        self.free_id(name, |id| {
            let Some(file) = file.filter(|_| keychain.available()) else {
                return Ok(true);
            };
            for name in own {
                let kept = keychain.get(&own_entry(file, id, name));
                if kept.map_err(ChangeError::SecretsNotKept)?.is_some() {
                    return Ok(false);
                }
            }
            Ok(true)
        })
    }
}

impl Original {
    /// What is secret of what its file has as text.
    fn written_secrets(&self) -> Vec<String> {
        let written = self.written.iter().filter_map(|name| {
            let Value::Text(text) = self.says.variables.get(name)? else {
                return None;
            };
            Some(secrets_of(text, &places_in_variable(name, text)))
        });
        written
            .flatten()
            .filter(|secret| !secret.is_empty())
            .collect()
    }
}

/// Keeps in `to` what `from` has, when it has something, and adds it to `kept`.
fn copy_entry(
    keychain: &dyn Keychain,
    from: &str,
    to: String,
    kept: &mut Vec<String>,
) -> Result<(), KeychainError> {
    if !keychain.available() {
        return Err(KeychainError::Unavailable);
    }
    let secret: Option<Secret> = keychain.get(from)?;
    if let Some(secret) = secret {
        // Before it is written: one that was, and does not read back, is forgotten too.
        kept.push(to.clone());
        keychain::remember(keychain, &to, &secret)?;
    }
    Ok(())
}

/// `text` with a variable of a request in the place of each `${…}`: what it takes from the person
/// is no secret that is written in it.
fn left_to_each(text: &str) -> String {
    const LEFT: &str = "{{theirs}}";
    let found = vars::variables(text).unwrap_or_default().into_iter();
    let user = found.filter_map(|variable| match variable {
        Variable::User(name) => Some((name, LEFT.to_owned())),
        Variable::Env(_) => None,
    });
    let user = user.collect();
    vars::expand(text, &user, &|_| Some(LEFT.to_owned())).unwrap_or_else(|_| text.to_owned())
}

/// What is after each `#`, also where it is a part of a value.
fn comments_in(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter_map(|line| Some(line.split_once('#')?.1))
}

/// Whether `text`, which is for people, may have one of `secrets` or another one.
fn may_tell(text: &str, secrets: &[String]) -> bool {
    !places_in_text(text).is_empty() || secrets.iter().any(|secret| text.contains(secret))
}
