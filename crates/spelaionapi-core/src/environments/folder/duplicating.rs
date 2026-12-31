//! Making a copy of an environment, in its own folder. Its secrets stay where they are unless the
//! person says that they go too: each environment has its own entries in the keychain, and one
//! never reads another's (ADR-002).

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use spelaion_files::Secret;
use spelaion_files::keychain::{self, Keychain, KeychainError};
use spelaion_files::reference::{ReferenceIn, SecretReference};
use spelaion_files::vars::{self, Variable};

use super::{ChangeError, EnvironmentsFolder};
use crate::collections::{SaveError, given, save_copy, written_name};
use crate::environments::model::{Environment, SecretAt, Value};
use crate::environments::reading::parse_environment;
use crate::environments::secret_values::{is_own, own_entry};
use crate::secrets::{is_secret_name, places_in_text, places_in_variable, secrets_of};
use crate::send::Client;

/// What becomes of the secrets of an environment in its copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretsInCopy {
    /// The copy has the same variables, and each one is asked for the first time that it is used.
    Left,
    /// The ones that are in the keychain are there for the copy too, and what is written in the
    /// file is in the copy's.
    Copied,
}

/// The variables of an environment that have a secret which a copy could take with it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SecretsToCopy {
    /// In the keychain, for them alone.
    pub kept: Vec<String>,
    /// Written in its file: the copy's would have them in clear too.
    pub written: Vec<String>,
}

/// One copy with secrets at a time, from when its name is found free until its file is there: another
/// one with that name would take the entries of this one for its own, and forget them when it fails.
/// One with none has no entry, and does not wait for the keychain of another.
static COPYING: Mutex<()> = Mutex::new(());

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
    /// What the person is asked about before the environment `id` is copied.
    pub fn secrets_to_copy(
        &self,
        id: &str,
        keychain: &dyn Keychain,
    ) -> Result<SecretsToCopy, ChangeError> {
        let original = self.original(id)?;
        let kept = self.kept_secrets(id, &original.own, keychain)?;
        let original = original.with(&kept);
        Ok(SecretsToCopy {
            kept: kept.into_iter().map(|(name, _)| name).collect(),
            written: original.written.into_iter().collect(),
        })
    }

    /// What the keychain has for each of `own`, variables of the environment `id`.
    fn kept_secrets(
        &self,
        id: &str,
        own: &BTreeSet<String>,
        keychain: &dyn Keychain,
    ) -> Result<Vec<(String, Secret)>, ChangeError> {
        let mut kept = Vec::new();
        if !own.is_empty() && keychain.available() {
            let file = self.references()?;
            for name in own {
                let secret = keychain.get(&own_entry(&file, id, name));
                if let Some(secret) = secret.map_err(ChangeError::KeychainDidNotAnswer)? {
                    kept.push((name.clone(), secret));
                }
            }
        }
        Ok(kept)
    }

    /// Makes a copy of the environment `id`, called `name`, and says its id. It says the same:
    /// what asks before a send goes with it. All of it is made or, with an error, nothing.
    pub fn duplicate(
        &self,
        id: &str,
        name: &str,
        secrets: SecretsInCopy,
        keychain: &dyn Keychain,
        client: &Client,
    ) -> Result<String, ChangeError> {
        let name = given(name)?;
        let original = self.original(id)?;
        let has_secrets = !original.own.is_empty() || !original.written.is_empty();
        let _one_at_a_time =
            has_secrets.then(|| COPYING.lock().unwrap_or_else(PoisonError::into_inner));
        let secrets_kept = self.kept_secrets(id, &original.own, keychain)?;
        let original = original.with(&secrets_kept);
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
                // One that is written in the file can be told anywhere in it, whole or a part.
                let is_clear = original.written.is_empty();
                let may_go = |text: &str| is_clear && !may_tell(text, &secrets_kept);
                now.description = now.description.filter(|text| may_go(text));
                // One can go on in the next line.
                let comments: Vec<&str> = comments_in(&original.text).collect();
                comments.iter().all(|text| may_go(text)) && may_go(&comments.join(" "))
            }
        };
        let file = if own.is_empty() {
            None
        } else {
            Some(self.references()?)
        };
        let copy = self.id_for_copy(name, file.as_ref(), &own, keychain, client)?;
        now.name = written_name(name, &copy);

        let mut kept = Vec::new();
        let forget = |kept: Vec<String>| {
            for entry in kept {
                // As far as the keychain lets it: nothing was there before.
                let _ = keychain::forget(keychain, &entry, &[]);
            }
        };
        if let (SecretsInCopy::Copied, Some(file)) = (secrets, &file) {
            if !keychain.available() {
                return Err(ChangeError::SecretsNotKept(KeychainError::Unavailable));
            }
            for (name, secret) in &secrets_kept {
                let entry = own_entry(file, &copy, name);
                // Before it is written: one that was, and does not read back, is forgotten too.
                kept.push(entry.clone());
                if let Err(error) = keychain::remember(keychain, &entry, secret) {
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
                Value::Secret(SecretAt { secret }) => is_in_its_command(secret),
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
        client: &Client,
    ) -> Result<String, ChangeError> {
        self.free_id(name, client, |id| {
            let Some(file) = file.filter(|_| keychain.available()) else {
                return Ok(true);
            };
            for name in own {
                let kept = keychain.get(&own_entry(file, id, name));
                if kept.map_err(ChangeError::KeychainDidNotAnswer)?.is_some() {
                    return Ok(false);
                }
            }
            Ok(true)
        })
    }
}

impl Original {
    /// With the variables that say what is a secret elsewhere: in the keychain, where `kept` has it,
    /// or in another variable.
    fn with(mut self, kept: &[(String, Secret)]) -> Self {
        let mut secrets: Vec<String> = Vec::new();
        secrets.extend(kept.iter().map(|(_, secret)| secret.expose().to_owned()));
        for (name, value) in &self.says.variables {
            if let Value::Text(text) = value {
                let text = left_to_each(text);
                for secret in secrets_of(&text, &places_in_variable(name, &text)) {
                    // Of an address it is `user:password`.
                    let password = secret.split_once(':').map(|(_, after)| after.to_owned());
                    secrets.extend(password);
                    secrets.push(secret);
                }
            }
        }
        for (name, value) in &self.says.variables {
            let written = match value {
                // A `$` is written twice.
                Value::Text(text) => text.replace("$$", "$"),
                Value::Secret(SecretAt { secret }) => match secret.parse() {
                    Ok(SecretReference::Command(command)) => command,
                    Ok(
                        SecretReference::Keychain
                        | SecretReference::KeychainNamed(_)
                        | SecretReference::Prompt
                        | SecretReference::Env(_)
                        | SecretReference::OnePassword(_),
                    )
                    | Err(_) => continue,
                },
            };
            if secrets.iter().any(|secret| says_it(&written, secret)) {
                self.written.insert(name.clone());
            }
        }
        self
    }
}

/// Whether `text`, what a variable is worth, is `secret` or has it. One that is very short is in many
/// that have nothing to do with it.
fn says_it(text: &str, secret: &str) -> bool {
    const SHORT: usize = 4;
    !secret.is_empty()
        && (text == secret || (secret.chars().count() >= SHORT && text.contains(secret)))
}

/// Whether `reference` is a command with a secret written in it.
fn is_in_its_command(reference: &str) -> bool {
    match reference.parse() {
        Ok(SecretReference::Command(command)) => {
            !places_in_text(&command).is_empty() || has_secret_option(&command)
        }
        Ok(
            SecretReference::Keychain
            | SecretReference::KeychainNamed(_)
            | SecretReference::Prompt
            | SecretReference::Env(_)
            | SecretReference::OnePassword(_),
        )
        | Err(_) => false,
    }
}

/// Whether an option of `command` says a secret, as `--password x`, `-px` or `-u ana:x`. What it takes
/// from somewhere else, as `$PASSWORD`, is none. `-p` is a port or a path for some programs: it is
/// taken for a password, and the person is asked.
fn has_secret_option(command: &str) -> bool {
    let is_secret = |says: &str| !says.is_empty() && !says.starts_with(['$', '%', '-']);
    let has_password = |says: &str| {
        let after = says.split_once(':').map(|(_, after)| after);
        after.is_some_and(is_secret)
    };
    let words = words_of(command);
    let mut words = words.iter().map(String::as_str).peekable();
    while let Some(word) = words.next() {
        let next = words.peek().copied().unwrap_or_default();
        let Some(option) = word.strip_prefix('-') else {
            continue;
        };
        let name = option.trim_start_matches('-');
        let found = match option.chars().next() {
            Some('p') if option.len() > 1 => is_secret(&option[1..]),
            Some('p') => is_secret(next),
            Some('u') if option.len() > 1 => has_password(&option[1..]),
            Some('u') => has_password(next),
            Some(_) if name == "user" => has_password(next),
            Some(_) => name.strip_prefix("user=").is_some_and(has_password),
            None => false,
        };
        // A file or an address where the secret is, is not the secret.
        let is_elsewhere = name.ends_with("-file") || name.ends_with("-stdin");
        if found || (is_secret_name(name) && !is_elsewhere && is_secret(next)) {
            return true;
        }
    }
    false
}

/// The words of `command`, without their quotes. A `\` is one: it is in every path of Windows.
fn words_of(command: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut quote = None;
    for letter in command.chars() {
        match quote {
            Some(open) if letter == open => quote = None,
            None if letter == '"' || letter == '\'' => quote = Some(letter),
            None if letter.is_whitespace() => words.push(String::new()),
            Some(_) | None => words
                .last_mut()
                .into_iter()
                .for_each(|word| word.push(letter)),
        }
    }
    // Between two spaces there is none.
    words.retain(|word| !word.is_empty());
    words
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
fn may_tell(text: &str, secrets: &[(String, Secret)]) -> bool {
    let together = |text: &str| -> String { text.split_whitespace().collect() };
    let whole = together(text);
    // In two lines too.
    let has = |secret: &str| {
        let own = together(secret);
        !secret.is_empty() && (text.contains(secret) || (!own.is_empty() && whole.contains(&own)))
    };
    !places_in_text(text).is_empty() || secrets.iter().any(|(_, secret)| has(secret.expose()))
}
