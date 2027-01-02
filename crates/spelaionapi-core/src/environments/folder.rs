//! The environments of a folder, `environments/<name>.toml` in a `.spelaion/` or in the personal
//! folder (ADR-002): read, saved and deleted. One that does not load is there beside the rest.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use spelaion_files::atomic::NewFileMode;
use spelaion_files::keychain::{Keychain, KeychainError};
use spelaion_files::reference::ReferenceIn;
use spelaion_files::types::{TypeConfig, type_id};
use spelaion_files::{FileOf, Secret};

use super::client_identity::{forget_password, has_own_password, keep_password};
use super::model::Environment;
use super::reading::{EnvironmentProblem, check_new, invalid, parse_environment};
use super::secret_values::{Changed, Renamed, forget_secrets, is_own, keep_secrets, references_in};
use super::tls_files::{authority_files, check_authorities};
use super::tunnel;
use super::types::{EnvironmentType, Types};
use crate::agents::NamesOfAgents;
use crate::collections::{
    SaveError, as_file_name, given, is_folder, is_link, is_read, is_reserved, is_variable_name,
    link_on_the_way, save, works_everywhere, written_name,
};
use crate::folders::{id_in_team, name_of_team};
use crate::problem::FileProblem;
use crate::send::Client;
use crate::trust::TrustedFolders;

mod duplicating;
mod profiles;
mod side_by_side;

pub use duplicating::{SecretsInCopy, SecretsToCopy};
pub use profiles::{OpenProfile, PasswordOf, ProfileEntry, ProfileSays, Profiles, UsedBy};
pub(crate) use side_by_side::UntilItFails;
pub use side_by_side::{Cell, Column};

const EXTENSION: &str = ".toml";

/// Where a folder keeps its environments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentsFolder {
    /// A `.spelaion/`, or the personal folder.
    folder: PathBuf,
    /// The person's: what an environment uses of theirs is there.
    personal: PathBuf,
    of: FileOf,
}

/// The environments of a folder, as their files were when they were read.
#[derive(Debug, Clone, Default)]
pub struct Environments {
    /// In alphabetical order.
    pub environments: Vec<EnvironmentEntry>,
    /// What is of none of them: a file whose name is not text, the types that do not load…
    pub problems: Vec<FileProblem>,
    /// The types that one can have. None when they do not load.
    pub types: Vec<EnvironmentType>,
}

#[derive(Debug, Clone)]
pub struct EnvironmentEntry {
    /// Its file's name with no extension.
    pub id: String,
    pub file: PathBuf,
    pub content: Result<Environment, FileProblem>,
    /// What its `env` names.
    pub kind: Option<EnvironmentType>,
}

impl EnvironmentEntry {
    /// What people see: its `name`, or its file's.
    pub fn name(&self) -> &str {
        let name = self.content.as_ref().ok().and_then(|e| e.name.as_deref());
        name.unwrap_or(&self.id)
    }
}

/// An environment that a request is sent in, as its files were when it was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenEnvironment {
    from: EnvironmentsFolder,
    pub id: String,
    pub says: Environment,
    /// What its `env` names. `None`: nothing, or only a label.
    pub kind: Option<EnvironmentType>,
    /// What the team says of that type, when it is a team's.
    teams_type: Option<TypeConfig>,
}

impl OpenEnvironment {
    /// The type that a team's environment names, and what the team says of it: one that it does
    /// not have now may have been what asked. `None`: it names none, or is the person's.
    pub(crate) fn teams_type(&self) -> Option<(String, Option<&TypeConfig>)> {
        self.from.is_of_a_team()?;
        let label = self.says.env.as_deref()?;
        let id = Some(type_id(label)).filter(|id| !id.is_empty())?;
        Some((id, self.teams_type.as_ref()))
    }

    /// The authorities that it names, from its folder, and where each one is. One that it cannot
    /// name is not here.
    pub(crate) fn authority_files(&self) -> Vec<(String, PathBuf)> {
        authority_files(self)
    }

    pub fn name(&self) -> &str {
        self.says.name.as_deref().unwrap_or(&self.id)
    }

    /// Its id among those of all the open folders.
    pub fn id_among_all(&self) -> String {
        match self.from.is_of_a_team() {
            Some(folder) => id_in_team(folder, &self.id),
            None => self.id.clone(),
        }
    }

    /// The name of the team's folder that it is in; `None` for one of the person's.
    pub fn team(&self) -> Option<String> {
        self.from.is_of_a_team().map(name_of_team)
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.from.folder
    }

    pub(super) fn personal(&self) -> &Path {
        &self.from.personal
    }

    pub(crate) fn of(&self) -> FileOf {
        self.from.of
    }

    /// Where its own file is, and what it names from there.
    pub(super) fn beside(&self) -> PathBuf {
        self.from.all()
    }

    /// What tells it from any other, for the connections that are kept open: two folders can
    /// have one of the same name.
    pub(super) fn key(&self) -> String {
        self.from.key(&self.id)
    }

    /// Whether its files still say what they said when it was opened.
    pub(super) fn is_as_it_was(&self) -> bool {
        self.from.open(&self.id).is_ok_and(|now| now == *self)
    }
}

/// Why an environment is not there to send with.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenError {
    #[error("there is no environment `{id}`")]
    NoEnvironment { id: String },
    /// Its own file, or the types that say what it asks.
    #[error("{0}")]
    DoesNotLoad(FileProblem),
}

/// Why an environment is not as it was asked to be.
#[derive(Debug, thiserror::Error)]
pub enum ChangeError {
    #[error("{0}")]
    File(#[from] SaveError),
    /// The file and the keychain are as they were.
    #[error("not saved, since its secrets were not kept: {0}")]
    SecretsNotKept(KeychainError),
    /// Nor is it deleted: its file says which they are.
    #[error("not deleted, since its secrets were not: {0}")]
    SecretsNotForgotten(KeychainError),
    /// The file is as it was. Its passwords may not be: one can be missing, or be another server's.
    #[error("{why}; and its passwords in the keychain could not be put back: {keychain}")]
    NotPutBack {
        /// Why it was not done.
        why: Box<ChangeError>,
        keychain: KeychainError,
    },
    /// A network profile that environments go through is not deleted.
    #[error("{name} is not deleted: {} environments go through it", by.len())]
    InUse { name: String, by: Vec<UsedBy> },
    /// Nor is it copied: what it has kept is not known, nor whether something is kept already for
    /// one called as the copy, whose secret the copy would then have.
    #[error("not copied, since the keychain did not answer: {0}")]
    KeychainDidNotAnswer(KeychainError),
}

/// The secrets that the person typed for an environment that is being saved.
#[derive(Debug, Clone, Default)]
pub struct NewSecrets {
    /// By their variable.
    pub variables: BTreeMap<String, Secret>,
    pub renamed: Vec<Renamed>,
    /// The one of its client certificate.
    pub key_password: Option<Secret>,
}

impl EnvironmentsFolder {
    /// What tells the environment `id` from any other, there or not: its cookies are asked for
    /// by it.
    pub fn key(&self, id: &str) -> String {
        self.folder.join(id).display().to_string()
    }

    /// The person's own, in their folder.
    pub fn personal(personal: &Path) -> Self {
        Self {
            folder: personal.to_path_buf(),
            personal: personal.to_path_buf(),
            of: FileOf::Person,
        }
    }

    /// A team's, in its `.spelaion/`.
    pub fn team(folder: &Path, personal: &Path) -> Self {
        Self {
            folder: folder.to_path_buf(),
            personal: personal.to_path_buf(),
            of: FileOf::Team,
        }
    }

    fn all(&self) -> PathBuf {
        self.folder.join("environments")
    }

    pub(super) fn is_of_a_team(&self) -> Option<&Path> {
        match self.of {
            FileOf::Person => None,
            FileOf::Team => Some(&self.folder),
        }
    }

    /// Tells what is trusted of a team's of a change that was made.
    fn tell(&self, change: impl FnOnce(&TrustedFolders, &Path)) {
        if let Some(folder) = self.is_of_a_team() {
            change(&TrustedFolders::new(&self.personal), folder);
        }
    }

    fn types(&self) -> Result<Types, FileProblem> {
        Types::load(&self.personal, self.is_of_a_team())
    }

    /// The link that every one of them would be read through: a pull can bring a folder as a
    /// link to anywhere.
    fn link(&self) -> Option<PathBuf> {
        self.is_of_a_team()?;
        link_on_the_way(&self.all())
    }

    /// The network profiles that one of these can name, in alphabetical order.
    pub fn tunnels(&self) -> Vec<String> {
        tunnel::names(&self.folder, self.of, &self.personal)
            .into_iter()
            .collect()
    }

    /// Reads every one. With no `environments` there are none.
    pub fn load(&self) -> Environments {
        self.load_with(self.types())
    }

    /// The environments of the team in `folder`, and what is wrong with the files that they
    /// name there. It reads nothing of the person's.
    pub(crate) fn check_team(folder: &Path) -> (Environments, Vec<(PathBuf, String)>) {
        let team = Self::team(folder, folder);
        let loaded = team.load_with(Types::of_the_team(folder));
        let mut wrong = Vec::new();
        for entry in &loaded.environments {
            let tls = entry.content.as_ref().ok().and_then(|e| e.tls.as_ref());
            for (file, problem) in check_authorities(folder, &team.all(), tls) {
                wrong.push((
                    entry.file.clone(),
                    format!("`tls.authorities`: {file}: {problem}"),
                ));
            }
        }
        (loaded, wrong)
    }

    fn load_with(&self, types: Result<Types, FileProblem>) -> Environments {
        let mut loaded = Environments::default();
        let types = match types {
            Ok(types) => {
                loaded.types = types.all();
                types
            }
            Err(problem) => {
                loaded.problems.push(problem);
                Types::default()
            }
        };
        if let Some(link) = self.link() {
            let reason = invalid("", EnvironmentProblem::Link);
            loaded.problems.push(FileProblem::new(&link, reason));
            return loaded;
        }
        let all = self.all();
        let entries = match std::fs::read_dir(&all) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return loaded,
            Err(error) => {
                loaded.problems.push(FileProblem::unreadable(&all, &error));
                return loaded;
            }
        };
        for entry in entries {
            let file = match entry {
                Ok(entry) => entry.path(),
                Err(error) => {
                    loaded.problems.push(FileProblem::unreadable(&all, &error));
                    continue;
                }
            };
            let name = file.file_name().unwrap_or_default();
            let Some(name) = name.to_str() else {
                if name.to_string_lossy().ends_with(EXTENSION) {
                    let reason = invalid("", EnvironmentProblem::NameNotText);
                    loaded.problems.push(FileProblem::new(&file, reason));
                }
                continue;
            };
            let Some(id) = name.strip_suffix(EXTENSION).filter(|id| is_read(id)) else {
                continue;
            };
            if is_folder(&file) {
                continue;
            }
            let content = self.read_file(&file, name);
            let label = content.as_ref().ok().and_then(|says| says.env.as_deref());
            loaded.environments.push(EnvironmentEntry {
                id: id.to_owned(),
                kind: label.and_then(|label| types.named(label)),
                content,
                file,
            });
        }
        loaded
            .environments
            .sort_by_cached_key(|one| (one.name().to_lowercase(), one.id.clone()));
        loaded
    }

    fn read_file(&self, file: &Path, name: &str) -> Result<Environment, FileProblem> {
        if is_reserved(name) {
            let reason = invalid("", EnvironmentProblem::ReservedFile);
            return Err(FileProblem::new(file, reason));
        }
        if self.of == FileOf::Team && is_link(file) {
            let reason = invalid("", EnvironmentProblem::Link);
            return Err(FileProblem::new(file, reason));
        }
        let text =
            std::fs::read_to_string(file).map_err(|error| FileProblem::unreadable(file, &error))?;
        parse_environment(file, &text, self.of)
    }

    /// The environment `id`, to send in it. One whose type is not known, because a file of types
    /// does not load, is not opened: it may be the one that asks first.
    pub fn open(&self, id: &str) -> Result<OpenEnvironment, OpenError> {
        let none = || OpenError::NoEnvironment { id: id.to_owned() };
        if !is_read(id) || self.link().is_some() {
            return Err(none());
        }
        let name = format!("{id}{EXTENSION}");
        let file = self.all().join(&name);
        // A team's link is refused below, with nothing asked of where it goes.
        let is_there = (self.of == FileOf::Team && is_link(&file)) || file.exists();
        if !is_there {
            return Err(none());
        }
        let says = self
            .read_file(&file, &name)
            .map_err(OpenError::DoesNotLoad)?;
        let label = says.env.as_deref().filter(|label| !label.trim().is_empty());
        let (kind, teams_type) = match label {
            Some(label) => {
                let types = self.types().map_err(OpenError::DoesNotLoad)?;
                (types.named(label), types.of_team(label).cloned())
            }
            None => (None, None),
        };
        Ok(OpenEnvironment {
            from: self.clone(),
            id: id.to_owned(),
            says,
            kind,
            teams_type,
        })
    }

    /// The team's environments that load, to be compared and not to send in them: what their
    /// types ask is not known.
    pub(crate) fn of_the_team(&self) -> Vec<OpenEnvironment> {
        let loaded = self.load_with(Ok(Types::default())).environments;
        let one = |entry: EnvironmentEntry| {
            Some(OpenEnvironment {
                from: self.clone(),
                id: entry.id,
                says: entry.content.ok()?,
                kind: None,
                teams_type: None,
            })
        };
        loaded.into_iter().filter_map(one).collect()
    }

    /// What the team says of each type; `None` when that does not load.
    pub(crate) fn types_of_the_team(&self) -> Option<BTreeMap<String, TypeConfig>> {
        Types::of_the_team(&self.folder).ok().map(Types::teams)
    }

    /// The file of `id`, to write it.
    fn file(&self, id: &str) -> Result<PathBuf, SaveError> {
        if let Some(file) = self.link() {
            return Err(SaveError::Link { file });
        }
        let name = format!("{id}{EXTENSION}");
        let file = self.all().join(&name);
        if is_read(id) && self.of == FileOf::Team && is_link(&file) {
            return Err(SaveError::Link { file });
        }
        if !is_read(id) || !(file.exists() || works_everywhere(id)) {
            return Err(SaveError::BadName {
                name: id.to_owned(),
            });
        }
        if is_reserved(&name) {
            let reason = invalid("", EnvironmentProblem::ReservedFile);
            return Err(SaveError::Invalid(FileProblem::new(&file, reason)));
        }
        Ok(file)
    }

    /// Whether there is something called as the file of `id`. It is not asked where a link goes.
    pub(super) fn is_taken(&self, id: &str) -> Result<bool, SaveError> {
        if let Some(file) = self.link() {
            return Err(SaveError::Link { file });
        }
        let file = self.all().join(format!("{id}{EXTENSION}"));
        Ok(is_link(&file) || file.exists())
    }

    /// Makes a new one called `name`, and says its id. It has no cookie of `client`, whose they are.
    pub fn create(&self, name: &str, client: &Client) -> Result<String, SaveError> {
        let name = given(name)?;
        let id = self.free_id(name, client, |_| Ok::<_, SaveError>(true))?;
        let says = Environment {
            name: written_name(name, &id),
            ..Environment::default()
        };
        self.write(&id, None, &says)?;
        Ok(id)
    }

    /// The id of a new one called `name`: the best of those that are free and `suits` takes. The
    /// cookies of one that had it, and that was not deleted here, are forgotten.
    fn free_id<E: From<SaveError>>(
        &self,
        name: &str,
        client: &Client,
        suits: impl Fn(&str) -> Result<bool, E>,
    ) -> Result<String, E> {
        let base = as_file_name(name);
        // Agents can use those by their name: a new one is not theirs because of one that is gone.
        let of_agents = NamesOfAgents::of_environments(&self.personal, self.is_of_a_team())
            .map_err(SaveError::DoesNotLoad)?;
        for n in 1..=10_000 {
            let id = match n {
                1 => base.clone(),
                n => format!("{base}-{n}"),
            };
            let can_be = works_everywhere(&id)
                && !is_reserved(&format!("{id}{EXTENSION}"))
                && !of_agents.has(&id);
            // With the sessions of another it would be sent as that one. While they cannot be deleted
            // its name is not used.
            if can_be
                && !self.is_taken(&id)?
                && suits(&id)?
                && client.forget_cookies(&self.key(&id)).is_ok()
            {
                return Ok(id);
            }
        }
        Err(SaveError::BadName { name: base }.into())
    }

    fn new_file(&self) -> NewFileMode {
        match self.of {
            FileOf::Person => NewFileMode::OwnerOnly,
            FileOf::Team => NewFileMode::Default,
        }
    }

    fn write(
        &self,
        id: &str,
        was: Option<&Environment>,
        now: &Environment,
    ) -> Result<(), SaveError> {
        let file = self.file(id)?;
        check_new(&file, now, self.of).map_err(SaveError::Invalid)?;
        save(&file, was, now, self.new_file(), |text| {
            parse_environment(&file, text, self.of)
        })?;
        self.tell(|trusted, folder| trusted.wrote_environment(folder, id, was, now));
        Ok(())
    }

    /// Makes the environment `id` say `now`, if its file still says `was`, and leaves the
    /// keychain as it says: `typed` has the new secrets, by their variable. Both or neither.
    pub fn save(
        &self,
        id: &str,
        was: &Environment,
        now: &Environment,
        typed: &BTreeMap<String, Secret>,
        renamed: &[Renamed],
        keychain: &dyn Keychain,
    ) -> Result<(), ChangeError> {
        let new = NewSecrets {
            variables: typed.clone(),
            renamed: renamed.to_vec(),
            key_password: None,
        };
        self.save_with(id, was, now, &new, keychain)
    }

    /// As `save`, with every secret that an environment can have.
    pub fn save_with(
        &self,
        id: &str,
        was: &Environment,
        now: &Environment,
        new: &NewSecrets,
        keychain: &dyn Keychain,
    ) -> Result<(), ChangeError> {
        check_new(&self.file(id)?, now, self.of).map_err(SaveError::Invalid)?;
        let uses_it = |says: &Environment| {
            says.variables.values().any(|v| is_own(Some(v))) || has_own_password(says.tls.as_ref())
        };
        if !uses_it(was) && !uses_it(now) {
            return Ok(self.write(id, Some(was), now)?);
        }
        let file = self.references()?;
        let NewSecrets {
            variables,
            renamed,
            key_password,
        } = new;
        let (old, new) = (&was.variables, &now.variables);
        let mut changed = keep_secrets(keychain, &file, id, old, new, variables, renamed)
            .map_err(ChangeError::SecretsNotKept)?;
        let tls = [was.tls.as_ref(), now.tls.as_ref()];
        let kept = keep_password(
            &mut changed,
            keychain,
            &file,
            id,
            tls,
            key_password.as_ref(),
        );
        if let Err(error) = kept {
            changed.undo(keychain);
            return Err(ChangeError::SecretsNotKept(error));
        }
        self.write(id, Some(was), now).map_err(|error| {
            changed.undo(keychain);
            error.into()
        })
    }

    fn references(&self) -> Result<ReferenceIn, SaveError> {
        references_in(&self.folder, self.of).map_err(|source| SaveError::Io {
            file: self.folder.clone(),
            source,
        })
    }

    /// Deletes the environment `id`, and before it the secrets that are its own: once it is
    /// gone nothing says which they were.
    pub fn delete(&self, id: &str, keychain: &dyn Keychain) -> Result<(), ChangeError> {
        let file = self.file(id)?;
        let failed = |source| SaveError::Io {
            file: file.clone(),
            source,
        };
        let text = match std::fs::read(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(failed(error).into()),
        };
        let text = String::from_utf8_lossy(&text);
        let own = self.own_secrets(&file, &text);
        let has_password = self.may_have_password(&file, &text);
        let changed = if own.is_empty() && !has_password {
            Changed::default()
        } else {
            let references = self.references()?;
            let mut changed = forget_secrets(keychain, &references, id, &own)
                .map_err(ChangeError::SecretsNotForgotten)?;
            if has_password
                && let Err(error) = forget_password(&mut changed, keychain, &references, id)
            {
                changed.undo(keychain);
                return Err(ChangeError::SecretsNotForgotten(error));
            }
            changed
        };
        match std::fs::remove_file(&file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                changed.undo(keychain);
                Err(failed(error).into())
            }
            Ok(()) | Err(_) => {
                self.tell(|trusted, folder| trusted.deleted_environment(folder, id));
                Ok(())
            }
        }
    }

    /// Whether `text`, an environment's, may have the password of its client certificate in an
    /// entry of its own: one that does not load is not known to have none.
    fn may_have_password(&self, file: &Path, text: &str) -> bool {
        match parse_environment(file, text, self.of) {
            Ok(says) => has_own_password(says.tls.as_ref()),
            Err(_) => text.contains("keychain"),
        }
    }

    /// The variables of `text`, an environment's, that may have an entry of their own. When it
    /// does not load they are not known, and each word that could be the name of one is taken:
    /// nothing else uses the entries that they would have.
    fn own_secrets(&self, file: &Path, text: &str) -> BTreeSet<String> {
        if let Ok(says) = parse_environment(file, text, self.of) {
            let own = says.variables.into_iter();
            return own
                .filter(|(_, value)| is_own(Some(value)))
                .map(|(name, _)| name)
                .collect();
        }
        // With no other way of writing it: a `\u006b` is not looked for.
        if !text.contains("keychain") {
            return BTreeSet::new();
        }
        let words = text.split(|c: char| !c.is_ascii() || !is_variable_name(&c.to_string()));
        words
            .flat_map(|word| [Some(word), word.strip_prefix("variables.")])
            .flatten()
            // `variables.token.secret`
            .flat_map(|word| [Some(word), word.strip_suffix(".secret")])
            .flatten()
            .filter(|word| is_variable_name(word))
            .map(str::to_owned)
            .collect()
    }
}
