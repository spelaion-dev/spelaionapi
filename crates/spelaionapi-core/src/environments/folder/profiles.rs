//! The network profiles of a folder, `tunnels/<name>.toml`, made, edited and deleted. SpelaionDB
//! and SpelaionSSH read the same files (ADR-001): one keeps all that is not changed here, and one
//! that does not load is never written. The name is the file's and does not change, as in those
//! two: their connections name it, and so do the entries of its passwords.
//!
//! - `text`: its text, edited in place.
//! - `passwords`: its own entries of the keychain, which follow it.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use sha2::{Digest, Sha256};
use spelaion_files::atomic::{self, NewFileMode};
use spelaion_files::keychain::Keychain;
use spelaion_files::profiles::{
    FoundProfile, PasswordRef, ProfileFile, ProfileHop, ProfileProxy, ProfileWay, TUNNELS_DIR,
    find_profiles, parse_profile, save_profile,
};
use spelaion_files::reference::{ReferenceProblem, SecretReference};
use spelaion_files::secret_reading::SecretSources;
use spelaion_files::{FileOf, Secret, edit, vars};

use super::{ChangeError, EXTENSION, EnvironmentsFolder};
use crate::collections::{SaveError, is_link, works_everywhere};
use crate::environments::reading::{EnvironmentProblem, invalid};
use crate::environments::secret_values::{ValueError, check_reference, expanded};
use crate::environments::tunnel::{TunnelProblem, way_here};
use crate::environments::types::Types;
use crate::problem::FileProblem;

mod passwords;
mod text;

pub use passwords::PasswordOf;

const SSH_PORT: u16 = 22;

/// Held while one is written: two at once would each write it without the other's change.
static SAVING: Mutex<()> = Mutex::new(());

/// The network profiles of a folder, as their files were when they were read.
#[derive(Debug, Clone, Default)]
pub struct Profiles {
    /// By name.
    pub profiles: Vec<ProfileEntry>,
    /// What is of none of them.
    pub problems: Vec<FileProblem>,
}

#[derive(Debug, Clone)]
pub struct ProfileEntry {
    /// Its path under `tunnels/` with no extension, with `/` between folders.
    pub name: String,
    pub content: Result<ProfileFile, FileProblem>,
    /// Why nothing is sent through it here, when what its file says is enough to know.
    pub not_used: Option<TunnelProblem>,
}

/// A profile, to be edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenProfile {
    pub says: ProfileFile,
    /// What tells its text from any other: it is saved over this one only.
    pub revision: String,
}

/// What this app changes in a profile. The rest of it stays as it is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileSays {
    pub connect_timeout: Option<u32>,
    pub keepalive_interval: Option<u32>,
    pub keepalive_count: Option<u32>,
    pub proxy: Option<ProfileProxy>,
    pub hops: Vec<ProfileHop>,
}

impl From<&ProfileFile> for ProfileSays {
    fn from(file: &ProfileFile) -> Self {
        let way = file.way_as_written();
        Self {
            connect_timeout: file.connect_timeout,
            keepalive_interval: file.keepalive_interval,
            keepalive_count: file.keepalive_count,
            proxy: way.proxy,
            hops: way.hops,
        }
    }
}

impl ProfileSays {
    /// `file`, saying this.
    fn over(&self, mut file: ProfileFile) -> ProfileFile {
        let mut way = file.way_as_written();
        way.proxy.clone_from(&self.proxy);
        way.hops.clone_from(&self.hops);
        file.set_way(way);
        file.connect_timeout = self.connect_timeout;
        file.keepalive_interval = self.keepalive_interval;
        file.keepalive_count = self.keepalive_count;
        file
    }
}

/// An environment that goes through a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedBy {
    /// Its name.
    pub environment: String,
    /// The name of its team's folder; `None` for one of the person's.
    pub team: Option<String>,
}

/// The profile that an environment goes through.
pub(crate) struct GoesThrough {
    /// The environment's name.
    pub environment: String,
    pub profile: String,
    /// Whose the profile is.
    pub of: FileOf,
}

/// Whether both are the same server, for the same user.
fn is_same_server(one: &ProfileHop, other: &ProfileHop) -> bool {
    let port = |hop: &ProfileHop| hop.port.unwrap_or(SSH_PORT);
    // As they are used: with no space around.
    one.host.trim() == other.host.trim()
        && port(one) == port(other)
        && one.user.trim() == other.user.trim()
}

impl From<edit::SaveError> for SaveError {
    fn from(error: edit::SaveError) -> Self {
        match error {
            edit::SaveError::Invalid(problem) => Self::Invalid(problem.into()),
            edit::SaveError::Refused(problem) => Self::DoesNotLoad(problem.into()),
            edit::SaveError::Io { file, source } => Self::Io { file, source },
            edit::SaveError::WouldNotReadBack { file, detail } => {
                Self::WouldNotReadBack { file, detail }
            }
        }
    }
}

fn revision_of(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether a new profile can have this name: the three products and every system can read it, and
/// it is nowhere but in `tunnels/`.
fn can_be_called(name: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    name.split('/')
        .all(|part| !part.starts_with('.') && part.chars().all(is_plain) && works_everywhere(part))
}

/// Whether `name` goes nowhere but down.
fn is_below(name: &str) -> bool {
    name.split('/').all(|part| {
        let mut parts = Path::new(part).components();
        let one = matches!(parts.next(), Some(Component::Normal(one)) if one == part);
        one && parts.next().is_none() && !part.contains('\\')
    })
}

impl EnvironmentsFolder {
    /// The link that `path`, from this folder, would be read or written through, when it is a
    /// team's: a pull can bring one to anywhere. Nothing past it is asked for.
    fn link_on(&self, path: &str) -> Option<PathBuf> {
        let mut at = self.is_of_a_team()?.to_path_buf();
        if is_link(&at) {
            return Some(at);
        }
        for part in path.split('/') {
            at.push(part);
            if is_link(&at) {
                return Some(at);
            }
        }
        None
    }

    /// Every network profile of this folder, the ones that do not load too.
    pub fn profiles(&self) -> Profiles {
        let is_linked = |file: &Path| FileProblem::new(file, invalid("", EnvironmentProblem::Link));
        if let Some(link) = self.link_on(TUNNELS_DIR) {
            return Profiles {
                profiles: Vec::new(),
                problems: vec![is_linked(&link)],
            };
        }
        let (found, problems) = find_profiles(&self.folder.join(TUNNELS_DIR));
        let entry = |one: FoundProfile| {
            let content = match self.of {
                FileOf::Team if is_link(&one.file) => Err(is_linked(&one.file)),
                FileOf::Team | FileOf::Person => one.state.map_err(Into::into),
            };
            let not_used = content.as_ref().ok();
            let not_used = not_used.and_then(|says| way_here(says, self.of).err());
            ProfileEntry {
                name: one.name,
                content,
                not_used,
            }
        };
        Profiles {
            profiles: found.into_iter().map(entry).collect(),
            problems: problems.into_iter().map(Into::into).collect(),
        }
    }

    /// Which profile each environment of this folder that names one goes through: a team's goes
    /// through one of the person's when its folder has none of that name. Not known when what the
    /// person gives to a name is not.
    pub(crate) fn going_through(
        &self,
        sources: &SecretSources,
    ) -> Result<Vec<GoesThrough>, FileProblem> {
        let own: BTreeSet<String> = match self.of {
            FileOf::Person => BTreeSet::new(),
            FileOf::Team => {
                let own = self.profiles().profiles.into_iter();
                own.map(|one| one.name).collect()
            }
        };
        let environments = self.load_with(Ok(Types::default())).environments;
        let mut through = Vec::new();
        for entry in environments {
            let written = entry
                .content
                .as_ref()
                .ok()
                .and_then(|says| says.tunnel.as_ref());
            let Some(written) = written else {
                continue;
            };
            let profile = match expanded("tunnel", written, &self.personal, sources) {
                Ok(profile) => profile.trim().to_owned(),
                Err(ValueError::UserFile(problem)) => return Err(problem),
                // One that is worth nothing here goes through none.
                Err(
                    ValueError::None { .. }
                    | ValueError::Missing { .. }
                    | ValueError::Reference { .. }
                    | ValueError::Secret { .. }
                    | ValueError::Folder { .. },
                ) => continue,
            };
            through.push(GoesThrough {
                environment: entry.name().to_owned(),
                of: match own.contains(&profile) {
                    true => FileOf::Team,
                    false => FileOf::Person,
                },
                profile,
            });
        }
        Ok(through)
    }

    /// The file of the profile `name` and its text. By its name as it is written, and not as each
    /// system tells them apart.
    fn read_profile(&self, name: &str) -> Result<Option<(PathBuf, String)>, SaveError> {
        if !is_below(name) {
            return Ok(None);
        }
        if let Some(file) = self.link_on(&format!("{TUNNELS_DIR}/{name}{EXTENSION}")) {
            return Err(SaveError::Link { file });
        }
        let found = find_profiles(&self.folder.join(TUNNELS_DIR)).0;
        let Some(found) = found.into_iter().find(|one| one.name == name) else {
            return Ok(None);
        };
        match std::fs::read_to_string(&found.file) {
            Ok(text) => Ok(Some((found.file, text))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(SaveError::Io {
                file: found.file,
                source,
            }),
        }
    }

    fn profile_file(&self, name: &str) -> PathBuf {
        let tunnels = self.folder.join(TUNNELS_DIR);
        tunnels.join(format!("{name}{EXTENSION}"))
    }

    /// The profile `name`, to be edited.
    pub fn open_profile(&self, name: &str) -> Result<OpenProfile, SaveError> {
        let Some((file, text)) = self.read_profile(name)? else {
            let file = self.profile_file(name);
            return Err(SaveError::Changed { file });
        };
        let says = parse_profile(&file, &text)
            .map_err(|problem| SaveError::DoesNotLoad(problem.into()))?;
        let revision = revision_of(&text);
        Ok(OpenProfile { says, revision })
    }

    /// Makes the profile `name`, and keeps in the keychain the passwords that were `typed`. Both or
    /// neither.
    pub fn create_profile(
        &self,
        name: &str,
        says: &ProfileSays,
        typed: &BTreeMap<PasswordOf, Secret>,
        keychain: &dyn Keychain,
    ) -> Result<(), ChangeError> {
        let _one_at_a_time = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
        if !can_be_called(name) {
            let name = name.to_owned();
            return Err(SaveError::BadName { name }.into());
        }
        if let Some(file) = self.link_on(&format!("{TUNNELS_DIR}/{name}{EXTENSION}")) {
            return Err(SaveError::Link { file }.into());
        }
        let file = self.profile_file(name);
        // Windows and macOS take both for one, and so do their keychains.
        let mut all = find_profiles(&self.folder.join(TUNNELS_DIR)).0.into_iter();
        let is_taken = all.any(|one| one.name.eq_ignore_ascii_case(name));
        if is_taken || std::fs::symlink_metadata(&file).is_ok() {
            return Err(SaveError::Exists { file }.into());
        }
        let now = says.over(ProfileFile::new(Default::default()));
        self.check_profile(&file, None, &now)?;
        let changed = passwords::keep(keychain, &self.entries(name)?, None, Some(&now), typed)
            .map_err(ChangeError::SecretsNotKept)?;
        if let Err(error) = save_profile(&file, &now, self.of) {
            changed.undo(keychain);
            return Err(SaveError::from(error).into());
        }
        self.tell(|trusted, folder| trusted.wrote_profile(folder, name, None, &now));
        Ok(())
    }

    /// Makes the profile `name` say `says`, if its text is still the one of `revision`, and leaves
    /// the keychain as it says. A password that was not typed again goes to no other server.
    pub fn save_profile(
        &self,
        name: &str,
        revision: &str,
        says: &ProfileSays,
        typed: &BTreeMap<PasswordOf, Secret>,
        keychain: &dyn Keychain,
    ) -> Result<(), ChangeError> {
        let _one_at_a_time = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
        let read = self.read_profile(name)?;
        let Some((file, text)) = read.filter(|(_, text)| revision_of(text) == revision) else {
            let file = self.profile_file(name);
            return Err(SaveError::Changed { file }.into());
        };
        let was = parse_profile(&file, &text)
            .map_err(|problem| SaveError::DoesNotLoad(problem.into()))?;
        let now = says.over(was.clone());
        self.check_profile(&file, Some(&was), &now)?;
        let new = text::edited(&file, &text, &was, &now)?;
        let entries = self.entries(name)?;
        let changed = passwords::keep(keychain, &entries, Some(&was), Some(&now), typed)
            .map_err(ChangeError::SecretsNotKept)?;
        if new != text {
            let mode = match self.of {
                FileOf::Person => NewFileMode::OwnerOnly,
                FileOf::Team => NewFileMode::Default,
            };
            if let Err(source) = atomic::replace(&file, new.as_bytes(), mode) {
                changed.undo(keychain);
                return Err(SaveError::Io { file, source }.into());
            }
        }
        self.tell(|trusted, folder| trusted.wrote_profile(folder, name, Some(&was), &now));
        Ok(())
    }

    /// Deletes the profile `name` with the passwords that are only its own: a new one of its name
    /// would send them to another server. Whether something goes through it is for `Folders` to say.
    pub(crate) fn delete_profile(
        &self,
        name: &str,
        keychain: &dyn Keychain,
    ) -> Result<(), ChangeError> {
        let _one_at_a_time = SAVING.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((file, text)) = self.read_profile(name)? else {
            return Ok(());
        };
        // Which passwords are its own is not known.
        let was = parse_profile(&file, &text)
            .map_err(|problem| SaveError::DoesNotLoad(problem.into()))?;
        let entries = self.entries(name)?;
        let changed = passwords::keep(keychain, &entries, Some(&was), None, &BTreeMap::new())
            .map_err(ChangeError::SecretsNotForgotten)?;
        match std::fs::remove_file(&file) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => {
                changed.undo(keychain);
                Err(SaveError::Io { file, source }.into())
            }
            Ok(()) | Err(_) => {
                self.tell(|trusted, folder| trusted.deleted_profile(folder, name));
                Ok(())
            }
        }
    }

    /// The entries of the keychain that are the profile `name`'s alone, in every product.
    fn entries(&self, name: &str) -> Result<impl Fn(PasswordOf) -> String + use<>, SaveError> {
        let scope = self.references()?.scope();
        let name = name.to_owned();
        Ok(move |of| match of {
            PasswordOf::Proxy => scope.proxy_password(&name),
            PasswordOf::Hop(n) => scope.hop_password(&name, n),
        })
    }

    /// Whether `file` can say `now`. It said `was`: a program that a team chose there stays, and no
    /// other is chosen here.
    fn check_profile(
        &self,
        file: &Path,
        was: Option<&ProfileFile>,
        now: &ProfileFile,
    ) -> Result<(), SaveError> {
        let wrong = |field: String, problem| {
            let reason = invalid(field, problem);
            Err(SaveError::Invalid(FileProblem::new(file, reason)))
        };
        let (was, way) = (was.map(ProfileFile::way_as_written), now.way_as_written());
        let programs: BTreeSet<String> = was.iter().flat_map(programs_of).collect();
        let password = |field: String, password: &Option<PasswordRef>| {
            let Some(PasswordRef { secret }) = password else {
                return Ok(());
            };
            match check_reference(secret, self.of) {
                Err(ReferenceProblem::RunsAProgram) if programs.contains(secret) => Ok(()),
                Err(problem) => wrong(field, EnvironmentProblem::Reference(problem)),
                Ok(()) => Ok(()),
            }
        };
        let text = |field: String, text: &str| {
            if text.trim().is_empty() {
                return wrong(field, EnvironmentProblem::Blank);
            }
            match vars::variables(text) {
                Ok(_) => Ok(()),
                Err(_) => wrong(field, EnvironmentProblem::NotReplaced),
            }
        };
        if let Some(proxy) = &way.proxy {
            text("proxy.host".into(), &proxy.host)?;
            if let Some(user) = &proxy.user {
                text("proxy.user".into(), user)?;
            }
            password("proxy.password".into(), &proxy.password)?;
        }
        for (n, hop) in way.hops.iter().enumerate() {
            let field = |own: &str| format!("hops.{}.{own}", n + 1);
            text(field("host"), &hop.host)?;
            text(field("user"), &hop.user)?;
            if hop.port == Some(0) {
                return wrong(field("port"), EnvironmentProblem::NotPort);
            }
            if hop.auth.is_empty() {
                return wrong(field("auth"), EnvironmentProblem::Blank);
            }
            if let Some(file) = &hop.identity_file {
                text(field("identity_file"), file)?;
            }
            password(field("password"), &hop.password)?;
            match &hop.command {
                Some(command) if command.trim().is_empty() => {
                    return wrong(field("command"), EnvironmentProblem::Blank);
                }
                Some(command) if self.of == FileOf::Team && !programs.contains(command) => {
                    return wrong(field("command"), EnvironmentProblem::RunsAProgram);
                }
                Some(_) | None => {}
            }
        }
        text::check(file, now)
    }
}

/// The programs that the proxy and the hops of a profile choose, as they are written.
fn programs_of(way: &ProfileWay) -> Vec<String> {
    let hops = way.hops.iter();
    let passwords = hops.clone().map(|hop| &hop.password);
    let passwords = passwords.chain(way.proxy.iter().map(|proxy| &proxy.password));
    let passwords = passwords.flatten().map(|password| &password.secret);
    let runs = |secret: &&String| {
        let reference = secret.parse::<SecretReference>();
        reference.is_ok_and(|reference| reference.runs_a_program())
    };
    let commands = hops.filter_map(|hop| hop.command.as_ref());
    commands
        .chain(passwords.filter(runs))
        .map(Clone::clone)
        .collect()
}
