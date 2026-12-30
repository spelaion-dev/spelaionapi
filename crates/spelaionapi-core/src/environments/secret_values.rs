//! What the variables of a send are worth, their secrets read from where the environment says
//! they are (ADR-002). A secret is a `Secret` until it is written in what is sent, and no error
//! here holds one.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

use spelaion_files::keychain::{self, Keychain, KeychainError};
use spelaion_files::keychain_names::FolderRoot;
use spelaion_files::reference::{
    ReferenceIn, ReferenceProblem, SecretReference, SecretSource, TeamPrograms, secret_source,
    shown_reference,
};
use spelaion_files::secret_reading::{ReadSecret, SecretError, SecretSources, read_secret};
use spelaion_files::user::load_user_variables;
use spelaion_files::vars::{self, Variable, VariableError};
use spelaion_files::{FileOf, Secret};

use super::folder::{ChangeError, OpenEnvironment};
use super::model::{KeyFile, SecretAt, Value};
use super::tls_files::{TlsFileProblem, key_in};
use crate::collections::{link_on_the_way, variable_names};
use crate::known_secrets::KnownSecrets;
use crate::problem::FileProblem;
use crate::secrets::{is_secret_name, may_be_secret, places_in_variable, secrets_of};
use crate::send::Uses;

/// What each variable of a send is worth. It may hold secrets: it has no `Debug`.
#[derive(Default)]
pub(crate) struct Values {
    by_name: BTreeMap<String, Worth>,
    /// The texts that may be a secret too, by the variable's name.
    may_be: Vec<(String, String)>,
}

enum Worth {
    Text(String),
    Secret(Secret),
}

impl Values {
    #[cfg(test)]
    pub fn of_a_secret(name: &str, secret: &str) -> Self {
        let mut values = Self::default();
        let secret = Worth::Secret(Secret::new(secret));
        values.by_name.insert(name.to_owned(), secret);
        values
    }

    /// Each name with what it is worth, which is no secret.
    #[cfg(test)]
    pub fn of_texts<'a>(texts: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut values = Self::default();
        for (name, text) in texts {
            let text = Worth::Text(text.to_owned());
            values.by_name.insert(name.to_owned(), text);
        }
        values
    }

    /// Each with its name, and whether it is a secret.
    #[cfg(test)]
    pub fn of(all: impl IntoIterator<Item = (String, String, bool)>) -> Self {
        let mut values = Self::default();
        for (name, value, is_secret) in all {
            let worth = if is_secret {
                Worth::Secret(Secret::new(value))
            } else {
                Worth::Text(value)
            };
            values.by_name.insert(name, worth);
        }
        values
    }

    /// Those of `names` that are no secret, each with what `instead` says in its place.
    pub fn with(
        mut self,
        names: &BTreeSet<String>,
        instead: impl Fn(&str, &str) -> String,
    ) -> Self {
        for (name, worth) in &mut self.by_name {
            if let Worth::Text(text) = worth
                && names.contains(name)
            {
                *text = instead(name, text);
            }
        }
        self
    }

    /// With the text `text` for `name` too.
    pub fn and(mut self, name: &str, text: &str) -> Self {
        let text = Worth::Text(text.to_owned());
        self.by_name.insert(name.to_owned(), text);
        self
    }

    /// The names of the texts that may be a secret too.
    pub fn may_be_secret(&self) -> impl Iterator<Item = &String> {
        self.may_be.iter().map(|(name, _)| name)
    }

    pub fn get(&self, name: &str) -> Option<String> {
        Some(match self.by_name.get(name)? {
            Worth::Text(text) => text.clone(),
            Worth::Secret(secret) => secret.expose().to_owned(),
        })
    }

    /// What `name` is worth, if it is no secret.
    pub fn text(&self, name: &str) -> Option<String> {
        match self.by_name.get(name)? {
            Worth::Text(text) => Some(text.clone()),
            Worth::Secret(_) => None,
        }
    }

    /// The same, if it may not be a secret either.
    pub fn told(&self, name: &str) -> Option<String> {
        let may_be = self.may_be.iter().any(|(own, _)| own == name);
        self.text(name).filter(|_| !may_be)
    }

    pub fn secret(&self, name: &str) -> Option<&Secret> {
        match self.by_name.get(name)? {
            Worth::Text(_) => None,
            Worth::Secret(secret) => Some(secret),
        }
    }

    /// Whether `value`, before it is replaced, has a secret of these.
    pub fn has_secret_in(&self, value: &str) -> bool {
        variable_names(value)
            .iter()
            .any(|name| self.secret(name).is_some())
    }

    /// All that has to be taken out of what came back.
    pub fn known(&self) -> KnownSecrets {
        let mut known = KnownSecrets::default();
        for (name, worth) in &self.by_name {
            if let Worth::Secret(secret) = worth {
                known.add(name, secret.expose());
            }
        }
        for (name, text) in &self.may_be {
            known.add_written(name, text);
        }
        known
    }

    /// The names of the secrets, in order.
    pub fn secrets(&self) -> Vec<String> {
        let is_secret = |name: &&String| self.secret(name).is_some();
        self.by_name.keys().filter(is_secret).cloned().collect()
    }
}

/// A secret that the person has to type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedSecret {
    /// The variable's.
    pub name: String,
    /// The entry of the keychain that it can be kept in; `None`: it is asked for each time.
    pub(super) entry: Option<String>,
}

impl AskedSecret {
    /// Whether it can be kept, and not asked for again.
    pub fn can_be_kept(&self) -> bool {
        self.entry.is_some()
    }
}

/// Why a variable has no value to send.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValueError {
    #[error("the variable `{name}` has no value")]
    None { name: String },
    /// `${user.<name>}` and `${env:<NAME>}` of its text that are worth nothing.
    #[error("the variable `{name}` needs {}", missing.join(", "))]
    Missing { name: String, missing: Vec<String> },
    /// The person's `user.toml`.
    #[error("{0}")]
    UserFile(FileProblem),
    #[error("the variable `{name}`: {problem}")]
    Reference {
        name: String,
        problem: ReferenceProblem,
    },
    #[error("the secret of the variable `{name}` was not read: {error}")]
    Secret { name: String, error: SecretError },
    #[error("the file of the variable `{name}`, {file}: {problem}")]
    KeyFile {
        name: String,
        /// As the environment's file has it.
        file: String,
        problem: TlsFileProblem,
    },
    /// It would be sent, and a private key never is.
    #[error("the variable `{name}` is the file of a key, which can only sign")]
    KeyElsewhere { name: String },
    /// Where the team's folder is, which the names of its secrets start with.
    #[error("the environment's folder could not be found: {detail}")]
    Folder { detail: String },
}

/// Whether `text` can be a secret's reference in a file of `of`'s: a team's chooses no program.
pub(super) fn check_reference(text: &str, of: FileOf) -> Result<(), ReferenceProblem> {
    let reference: SecretReference = text.parse()?;
    match of {
        FileOf::Team if reference.runs_a_program() => Err(ReferenceProblem::RunsAProgram),
        FileOf::Team | FileOf::Person => Ok(()),
    }
}

/// What the entry of a variable is called. The environment is in it: one never reads another's.
fn own_name(environment: &str, variable: &str) -> String {
    format!("environment/{environment}/{variable}/value")
}

/// Whose the references of a file in `folder` are.
pub(super) fn references_in(folder: &Path, of: FileOf) -> io::Result<ReferenceIn> {
    Ok(match of {
        FileOf::Person => ReferenceIn::Person,
        FileOf::Team => {
            if link_on_the_way(folder).is_some() {
                return Err(io::Error::other("it is a link"));
            }
            ReferenceIn::Team {
                root: FolderRoot::of(folder.parent().unwrap_or(folder))?,
                programs: TeamPrograms::Refuse,
            }
        }
    })
}

/// The keychain entry that is `variable`'s alone.
pub(super) fn own_entry(file: &ReferenceIn, environment: &str, variable: &str) -> String {
    file.scope().entry(&own_name(environment, variable))
}

/// Whether the secret is in the variable's own entry, which nothing else uses.
pub(super) fn is_own(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Secret(SecretAt { secret })) => {
            matches!(secret.parse(), Ok(SecretReference::Keychain))
        }
        Some(Value::Text(_) | Value::KeyFile(_)) | None => false,
    }
}

/// What the variables that `uses` names are worth in `environment`, and which ones the person has to say.
/// `typed` has what they already said.
pub(super) fn read_values(
    environment: &OpenEnvironment,
    uses: &Uses,
    typed: &BTreeMap<String, Secret>,
    sources: &SecretSources,
) -> Result<(Values, Vec<AskedSecret>), ValueError> {
    // Before any secret is read, which may ask to unlock the keychain or start a program.
    let (mut values, secrets) = read_texts(environment, uses, sources)?;
    let mut asked = Vec::new();
    if secrets.is_empty() {
        return Ok((values, asked));
    }
    let file = references_in(environment.folder(), environment.of()).map_err(|error| {
        ValueError::Folder {
            detail: error.to_string(),
        }
    })?;
    for (name, at) in secrets {
        let read = match (typed.get(name), at) {
            (_, At::KeyFile(written)) => {
                let whole = expanded(name, written, environment.personal(), sources)?;
                let not_read = |problem| ValueError::KeyFile {
                    name: name.clone(),
                    file: written.clone(),
                    problem,
                };
                ReadSecret::Found(key_in(environment, &whole).map_err(not_read)?)
            }
            (Some(secret), At::Reference(_)) => ReadSecret::Found(secret.clone()),
            (None, At::Reference(reference)) => {
                let own = own_entry(&file, &environment.id, name);
                let source: SecretSource =
                    secret_source(reference, &file, &own).map_err(|problem| {
                        ValueError::Reference {
                            name: name.clone(),
                            problem,
                        }
                    })?;
                read_secret(&source, &[], sources).map_err(|error| ValueError::Secret {
                    name: name.clone(),
                    error,
                })?
            }
        };
        match read {
            ReadSecret::Found(secret) => {
                values.by_name.insert(name.clone(), Worth::Secret(secret));
            }
            ReadSecret::Ask { remember_in } => asked.push(AskedSecret {
                name: name.clone(),
                entry: remember_in,
            }),
        }
    }
    Ok((values, asked))
}

/// What the variables that `uses` names are worth, with what `instead` says of its name in the
/// place of each secret: none is read, and no program is run.
pub(super) fn values_without_secrets(
    environment: &OpenEnvironment,
    uses: &Uses,
    sources: &SecretSources,
    instead: impl Fn(&str) -> String,
) -> Result<Values, ValueError> {
    let (mut values, secrets) = read_texts(environment, uses, sources)?;
    for (name, _) in secrets {
        let word = Secret::new(instead(name));
        values.by_name.insert(name.clone(), Worth::Secret(word));
    }
    Ok(values)
}

/// A secret of an environment: the name of its variable, and where it is.
type SecretNamed<'a> = (&'a String, At<'a>);

/// Where a secret is, as the environment's file has it.
enum At<'a> {
    Reference(&'a String),
    KeyFile(&'a String),
}

/// The variables that are no secret, and the ones that are.
fn read_texts<'a>(
    environment: &'a OpenEnvironment,
    uses: &'a Uses,
    sources: &SecretSources,
) -> Result<(Values, Vec<SecretNamed<'a>>), ValueError> {
    let mut values = Values::default();
    let mut secrets = Vec::new();
    for name in &uses.names {
        match environment.says.variables.get(name) {
            None => return Err(ValueError::None { name: name.clone() }),
            Some(Value::Text(text)) => {
                let from = text;
                let text = expanded(name, from, environment.personal(), sources)?;
                if is_whole_secret(name, from, &text) {
                    values.may_be.push((name.clone(), text.clone()));
                } else {
                    // Without the rest: the server of an address is in any answer.
                    let secrets = secrets_of(&text, &places_in_variable(name, &text)).into_iter();
                    let secrets = secrets.map(|secret| (name.clone(), secret));
                    values.may_be.extend(secrets);
                }
                values.by_name.insert(name.clone(), Worth::Text(text));
            }
            Some(Value::Secret(at)) => secrets.push((name, At::Reference(&at.secret))),
            // Whoever writes a request says where each variable goes, and may be a team.
            Some(Value::KeyFile(_)) if !uses.only_sign.contains(name) => {
                return Err(ValueError::KeyElsewhere { name: name.clone() });
            }
            Some(Value::KeyFile(KeyFile { secret_file })) => {
                secrets.push((name, At::KeyFile(secret_file)));
            }
        }
    }
    // Nothing is asked for one that is not sent: what it is compared with is then not known.
    for name in &uses.to_compare {
        if let Some(Value::Text(text)) = environment.says.variables.get(name)
            && let Ok(text) = expanded(name, text, environment.personal(), sources)
        {
            values.by_name.insert(name.clone(), Worth::Text(text));
        }
    }
    Ok((values, secrets))
}

/// As `read_values`, with `word` in the place of each secret, and of each text that may be one:
/// none is read, nor asked for.
pub(super) fn values_with_words(
    environment: &OpenEnvironment,
    uses: &Uses,
    mut word: impl FnMut(&str) -> String,
    sources: &SecretSources,
) -> Result<Values, ValueError> {
    let mut values = Values::default();
    for name in uses.names.iter().chain(&uses.to_compare) {
        let worth = match environment.says.variables.get(name) {
            None if uses.names.contains(name) => {
                return Err(ValueError::None { name: name.clone() });
            }
            None => continue,
            // As in a send: a key that is a file only signs.
            Some(Value::KeyFile(_))
                if uses.names.contains(name) && !uses.only_sign.contains(name) =>
            {
                return Err(ValueError::KeyElsewhere { name: name.clone() });
            }
            Some(Value::Secret(_) | Value::KeyFile(_)) => Worth::Secret(Secret::new(word(name))),
            Some(Value::Text(text)) => {
                let worth = expanded(name, text, environment.personal(), sources)?;
                if may_be_told(name, text, &worth) {
                    Worth::Text(worth)
                } else {
                    let word = word(name);
                    values.may_be.push((name.clone(), word.clone()));
                    Worth::Text(word)
                }
            }
        };
        values.by_name.insert(name.clone(), worth);
    }
    Ok(values)
}

/// What the variables that an environment has as a text are worth. No `Debug`.
#[derive(Default)]
pub(crate) struct Texts {
    pub told: BTreeMap<String, String>,
    /// The ones that may be secret by what they are called or say.
    pub may_be: Vec<(String, Secret)>,
}

/// The ones of `environment`, without those that have no value here. Reads no secret.
pub(crate) fn texts_in(environment: &OpenEnvironment, sources: &SecretSources) -> Texts {
    let mut texts = Texts::default();
    for (name, value) in &environment.says.variables {
        let Value::Text(text) = value else {
            continue;
        };
        let Ok(worth) = expanded(name, text, environment.personal(), sources) else {
            continue;
        };
        if may_be_told(name, text, &worth) {
            texts.told.insert(name.clone(), worth);
        } else {
            texts.may_be.push((name.clone(), Secret::new(worth)));
        }
    }
    texts
}

/// `text`, of the variable `name`, with its `${…}` replaced.
pub(super) fn expanded(
    name: &str,
    text: &str,
    personal: &Path,
    sources: &SecretSources,
) -> Result<String, ValueError> {
    let is_of_the_person = |variable: &Variable| matches!(variable, Variable::User(_));
    let user = if vars::variables(text).is_ok_and(|all| all.iter().any(is_of_the_person)) {
        load_user_variables(personal).map_err(|problem| ValueError::UserFile(problem.into()))?
    } else {
        BTreeMap::new()
    };
    vars::expand(text, &user, sources.environment.as_ref()).map_err(|error| {
        let missing = match error {
            VariableError::Missing { variables } => {
                variables.iter().map(ToString::to_string).collect()
            }
            // The file did not load with one of these.
            VariableError::Unclosed
            | VariableError::NotAVariable { .. }
            | VariableError::InvalidName { .. } => vec!["${…}".to_owned()],
        };
        ValueError::Missing {
            name: name.to_owned(),
            missing,
        }
    })
}

/// What a variable is worth, as it can be shown: never a secret, nor what may be one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Text(String),
    /// A text that may be a secret, by its name or its shape.
    Hidden,
    /// Where it is read when it is sent.
    Secret {
        reference: String,
    },
    /// Nothing gives it a value here.
    None,
    /// `${…}` that are worth nothing.
    Missing(Vec<String>),
    UserFile(FileProblem),
}

/// Whether `worth`, which the text of the variable `name` is worth, can be shown: it is no secret,
/// nor has one inside.
fn may_be_told(name: &str, text: &str, worth: &str) -> bool {
    !is_whole_secret(name, text, worth) && places_in_variable(name, worth).is_empty()
}

/// Whether the name of a variable, those of what it takes from the person or the shape of what it
/// is worth say that it is a secret.
fn is_whole_secret(name: &str, text: &str, worth: &str) -> bool {
    let is_of_a_secret = |variable: &Variable| match variable {
        Variable::User(name) | Variable::Env(name) => is_secret_name(name),
    };
    let takes_one = vars::variables(text).is_ok_and(|all| all.iter().any(is_of_a_secret));
    takes_one || is_secret_name(name) || may_be_secret(name, worth)
}

/// Reads no secret.
pub(super) fn shown(
    environment: Option<&OpenEnvironment>,
    name: &str,
    sources: &SecretSources,
) -> Shown {
    let Some((environment, value)) =
        environment.and_then(|own| Some((own, own.says.variables.get(name)?)))
    else {
        return Shown::None;
    };
    match value {
        Value::Secret(at) => Shown::Secret {
            reference: shown_reference(&at.secret).to_owned(),
        },
        Value::KeyFile(at) => Shown::Secret {
            reference: at.secret_file.clone(),
        },
        Value::Text(text) => match expanded(name, text, environment.personal(), sources) {
            Ok(shown) if may_be_told(name, text, &shown) => Shown::Text(shown),
            Ok(_) => Shown::Hidden,
            Err(ValueError::Missing { missing, .. }) => Shown::Missing(missing),
            Err(ValueError::UserFile(problem)) => Shown::UserFile(problem),
            Err(
                ValueError::None { .. }
                | ValueError::Reference { .. }
                | ValueError::Secret { .. }
                | ValueError::KeyFile { .. }
                | ValueError::KeyElsewhere { .. }
                | ValueError::Folder { .. },
            ) => Shown::None,
        },
    }
}

/// A variable that has another name, and goes on with its secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renamed {
    pub from: String,
    pub to: String,
}

/// What was changed in the keychain, to leave it as it was if the rest cannot be done.
#[derive(Default)]
pub(super) struct Changed {
    /// Each entry with what it had, in the order they were changed.
    before: Vec<(String, Option<Secret>)>,
}

impl Changed {
    pub fn remember(
        &mut self,
        keychain: &dyn Keychain,
        entry: String,
        secret: &Secret,
    ) -> Result<(), KeychainError> {
        if !keychain.available() {
            return Err(KeychainError::Unavailable);
        }
        let had = keychain.get(&entry)?;
        self.before.push((entry.clone(), had));
        keychain::remember(keychain, &entry, secret)
    }

    pub fn forget(&mut self, keychain: &dyn Keychain, entry: String) -> Result<(), KeychainError> {
        if !keychain.available() {
            return Ok(());
        }
        let Some(had) = keychain.get(&entry)? else {
            return Ok(());
        };
        self.before.push((entry.clone(), Some(had)));
        keychain::forget(keychain, &entry, &[])
    }

    /// Puts everything back, as far as the keychain lets it.
    pub fn undo(self, keychain: &dyn Keychain) {
        let _ = self.put_back(keychain);
    }

    /// As `undo`, for what was not done because of `why`: it tells that too, and whether something
    /// could not be put back.
    pub fn undo_or_say(self, keychain: &dyn Keychain, why: ChangeError) -> ChangeError {
        match self.put_back(keychain) {
            Ok(()) => why,
            Err(keychain) => ChangeError::NotPutBack {
                why: Box::new(why),
                keychain,
            },
        }
    }

    /// The last one first, since two entries can be the same one. All are tried even if one fails.
    fn put_back(self, keychain: &dyn Keychain) -> Result<(), KeychainError> {
        let mut all = Ok(());
        for (entry, had) in self.before.into_iter().rev() {
            // It was not changed: what failed may be that.
            if keychain.get(&entry).is_ok_and(|has| has == had) {
                continue;
            }
            all = all.and(match had {
                Some(secret) => keychain::remember(keychain, &entry, &secret),
                None => keychain::forget(keychain, &entry, &[]),
            });
        }
        all
    }
}

/// Leaves the keychain as an environment that is being saved says it: what was typed is kept, a
/// secret follows its variable's name, and one that nothing uses any more is forgotten. All of
/// it or, with an error, nothing: the same can then be asked for again.
pub(super) fn keep_secrets(
    keychain: &dyn Keychain,
    file: &ReferenceIn,
    environment: &str,
    was: &BTreeMap<String, Value>,
    now: &BTreeMap<String, Value>,
    typed: &BTreeMap<String, Secret>,
    renamed: &[Renamed],
) -> Result<Changed, KeychainError> {
    let mut changed = Changed::default();
    let entry = |variable: &str| own_entry(file, environment, variable);
    match change_secrets(keychain, &entry, was, now, typed, renamed, &mut changed) {
        Ok(()) => Ok(changed),
        Err(error) => {
            changed.undo(keychain);
            Err(error)
        }
    }
}

fn change_secrets(
    keychain: &dyn Keychain,
    entry: &dyn Fn(&str) -> String,
    was: &BTreeMap<String, Value>,
    now: &BTreeMap<String, Value>,
    typed: &BTreeMap<String, Secret>,
    renamed: &[Renamed],
    changed: &mut Changed,
) -> Result<(), KeychainError> {
    // Read before any is written: two can exchange their names.
    let mut moved = Vec::new();
    for Renamed { from, to } in renamed {
        let goes_on = is_own(was.get(from)) && is_own(now.get(to)) && !typed.contains_key(to);
        if goes_on && let Some(secret) = keychain.get(&entry(from))? {
            moved.push((to, secret));
        }
    }
    let typed = typed.iter().filter(|(name, _)| is_own(now.get(*name)));
    let written: Vec<_> = moved
        .iter()
        .map(|(name, secret)| (*name, secret))
        .chain(typed)
        .collect();
    let mut left = Vec::new();
    for name in was.keys().filter(|name| is_own(was.get(*name))) {
        let took_another_name = renamed.iter().any(|one| one.from == *name);
        let is_written = written.iter().any(|(own, _)| *own == name);
        if is_written || (is_own(now.get(name)) && !took_another_name) {
            continue;
        }
        // Windows' keychain ignores case: `Token` is then the entry that `token` is written in.
        // Looked at before that, when they can only have the same by being the same.
        let other_case = written
            .iter()
            .find(|(own, _)| own.eq_ignore_ascii_case(name));
        if let Some((own, _)) = other_case
            && keychain.get(&entry(own))? == keychain.get(&entry(name))?
        {
            continue;
        }
        left.push(name);
    }
    for (name, secret) in &written {
        changed.remember(keychain, entry(name), secret)?;
    }
    for name in left {
        changed.forget(keychain, entry(name))?;
    }
    Ok(())
}

/// Forgets the entries of `variables`, all or, with an error, none.
pub(super) fn forget_secrets(
    keychain: &dyn Keychain,
    file: &ReferenceIn,
    environment: &str,
    variables: &BTreeSet<String>,
) -> Result<Changed, KeychainError> {
    let mut changed = Changed::default();
    for name in variables {
        if let Err(error) = changed.forget(keychain, own_entry(file, environment, name)) {
            changed.undo(keychain);
            return Err(error);
        }
    }
    Ok(changed)
}
