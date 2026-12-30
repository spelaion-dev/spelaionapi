//! The network profile that an environment names: `tunnels/<name>.toml` of its team's folder or,
//! if it has none of that name, of the person's (as in SpelaionSSH). It is gone through whole or
//! not at all: one with a part that is not spoken here is refused.
//!
//! A team's never chooses a program, and is compared with what the person trusted, as the team's
//! `known_hosts` is: what was read to be compared is what is used.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use spelaion_files::keychain_names::KeychainScope;
use spelaion_files::known_hosts::{known_hosts_entries, trusted_text};
use spelaion_files::profiles::{
    AuthMethod, FoundProfile, PasswordRef, ProfileFile, ProfileHop, ProfileProxyKind, ProfileWay,
    TUNNELS_DIR, find_profiles, parse_profile,
};
use spelaion_files::reference::{ReferenceProblem, SecretSource, secret_source};
use spelaion_files::secret_reading::{ReadSecret, SecretError, SecretSources, read_secret};
use spelaion_files::vars::{self, VariableError};
use spelaion_files::{FileOf, Secret};
use spelaion_transport as transport;
use spelaion_transport::{ConnectOptions, HopSpec, KnownHosts, ProxySpec, RouteSpec, TeamFile};

use super::folder::OpenEnvironment;
use super::preparing::{NotSent, persons_variables};
use super::secret_values::references_in;
use crate::collections::{is_link, link_on_the_way};
use crate::problem::FileProblem;
use crate::send::{Route, RouteParts, Way};

/// The file of the keys of SSH servers, in a team's folder and in the person's.
pub(crate) const KNOWN_HOSTS_FILE: &str = "known_hosts";

const SSH_PORT: u16 = 22;

/// Why a network profile is not gone through. Nothing went out, and nothing here has a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TunnelProblem {
    /// Neither beside the environment nor in the person's folder.
    #[error("there is no such network profile")]
    NotThere,
    #[error("{0}")]
    DoesNotLoad(FileProblem),
    #[error("{} is a link, and a team's file cannot be one", .0.display())]
    Link(PathBuf),
    #[error("it goes through an AWS SSM session, which SpelaionAPI does not speak")]
    Ssm,
    #[error("it goes through Kubernetes, which SpelaionAPI does not speak")]
    Kubernetes,
    /// Its `[before]`. Going through it as if it said nothing could send in the clear, or
    /// elsewhere, what was to go through a VPN.
    #[error(
        "the program `{program}` has to run before it opens ([before]), and SpelaionAPI does not \
         run it yet"
    )]
    Before { program: String },
    #[error("`{field}` chooses a program to run, and a team's file cannot")]
    RunsAProgram { field: String },
    #[error("`{field}` needs {}", missing.join(", "))]
    Missing { field: String, missing: Vec<String> },
    #[error("`{field}` is empty")]
    Empty { field: String },
    #[error("`{field}` has to be a whole path, or start with `~/`")]
    NotWhole { field: String },
    #[error("`{field}`: {problem}")]
    Reference {
        field: String,
        problem: ReferenceProblem,
    },
    #[error("`{field}` was not read: {error}")]
    Secret { field: String, error: SecretError },
    /// Where it is, which the names of its secrets start with.
    #[error("its folder could not be found: {detail}")]
    Folder { detail: String },
}

/// The profile that an environment names, as its file was read.
pub(super) struct Named {
    pub name: String,
    says: ProfileFile,
    of: FileOf,
    /// Where its `tunnels/` is.
    folder: PathBuf,
    file: PathBuf,
    /// What the team's `known_hosts` has, when the environment is a team's.
    team_hosts: Option<TeamFile>,
}

/// What a send uses of its team's to go through a profile.
pub(crate) struct TeamsTunnel<'a> {
    pub name: &'a str,
    /// `None`: it is not the team's, or not any more.
    pub says: Option<&'a ProfileFile>,
    pub known_hosts: Option<&'a str>,
}

impl Named {
    pub fn of_the_team(&self) -> TeamsTunnel<'_> {
        TeamsTunnel {
            name: &self.name,
            says: (self.of == FileOf::Team).then_some(&self.says),
            known_hosts: self.team_hosts.as_ref().map(|file| file.text.as_str()),
        }
    }
}

fn not_sent(name: &str) -> impl Fn(TunnelProblem) -> NotSent + '_ {
    |problem| NotSent::Tunnel {
        name: name.to_owned(),
        problem: Box::new(problem),
    }
}

/// What a team's `known_hosts` has. An error is never as if it had nothing: a key that it says is
/// revoked would be asked about.
pub(crate) fn team_known_hosts(folder: &Path) -> Result<Option<String>, TunnelProblem> {
    let file = folder.join(KNOWN_HOSTS_FILE);
    if let Some(link) = link_on_the_way(&file) {
        return Err(TunnelProblem::Link(link));
    }
    match std::fs::read_to_string(&file) {
        // One that says nothing is as none.
        Ok(text) if known_hosts_entries(&text).is_empty() => Ok(None),
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(TunnelProblem::DoesNotLoad(FileProblem::unreadable(
            &file, &error,
        ))),
    }
}

/// The profiles of a team that load, by name.
pub(crate) fn team_profiles(folder: &Path) -> BTreeMap<String, ProfileFile> {
    let ours = profiles_in(folder, FileOf::Team).into_iter();
    ours.filter_map(|one| Some((one.name, one.state.ok()?)))
        .collect()
}

/// The profiles of `folder`, by name, as [`read_profiles`] finds them.
pub(super) fn profiles_in(folder: &Path, of: FileOf) -> Vec<FoundProfile> {
    read_profiles(folder, of).0
}

/// The profiles of `folder`, by name, and what could not be read. A team's that is a link does not
/// load, and where it goes is not asked: it can be another machine, and a pull can bring one. When
/// its folder is behind one, nothing is found: that is for the caller to tell.
pub(super) fn read_profiles(
    folder: &Path,
    of: FileOf,
) -> (Vec<FoundProfile>, Vec<spelaion_files::FileProblem>) {
    let tunnels = folder.join(TUNNELS_DIR);
    let (mut found, mut problems) = match of {
        FileOf::Person => return find_profiles(&tunnels),
        FileOf::Team => (Vec::new(), Vec::new()),
    };
    if link_on_the_way(&tunnels).is_some() || std::fs::symlink_metadata(&tunnels).is_err() {
        return (found, problems);
    }
    let mut folders = vec![(tunnels, String::new())];
    while let Some((folder, above)) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) => {
                problems.push(spelaion_files::FileProblem::folder_unreadable(
                    &folder, &error,
                ));
                continue;
            }
        };
        for entry in entries.flatten() {
            let (file, name) = (entry.path(), entry.file_name());
            let Some(name) = name.to_str() else {
                problems.push(spelaion_files::FileProblem::name_not_text(&file));
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if !name.starts_with('.') {
                    folders.push((file, format!("{above}{name}/")));
                }
                continue;
            }
            let Some(own) = name.strip_suffix(".toml") else {
                continue;
            };
            let text = match kind.is_symlink() {
                true => Err(io::Error::other(
                    "it is a link, which a team's file cannot be",
                )),
                false => std::fs::read_to_string(&file),
            };
            let state = text
                .map_err(|error| spelaion_files::FileProblem::unreadable(&file, &error))
                .and_then(|text| parse_profile(&file, &text));
            found.push(FoundProfile {
                name: format!("{above}{own}"),
                file,
                state,
            });
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    (found, problems)
}

/// The names of the profiles that an environment of `folder` can have, the ones that do not load
/// too: its own and the person's.
pub(super) fn names(folder: &Path, of: FileOf, personal: &Path) -> BTreeSet<String> {
    let all = [(folder, of), (personal, FileOf::Person)];
    let all = all.map(|(folder, of)| profiles_in(folder, of));
    all.into_iter().flatten().map(|one| one.name).collect()
}

/// The profile that `environment` names, if it names one. Reads no secret.
pub(super) fn named(
    environment: &OpenEnvironment,
    sources: &SecretSources,
) -> Result<Option<Named>, NotSent> {
    let Some(written) = &environment.says.tunnel else {
        return Ok(None);
    };
    let user = persons_variables(environment, std::iter::once(written))?;
    let name = vars::expand(written, &user, sources.environment.as_ref())
        .map_err(|error| not_sent(written)(missing("tunnel", &error)))?;
    let name = name.trim().to_owned();
    find(environment, &name).map(Some).map_err(not_sent(&name))
}

pub(super) fn find(environment: &OpenEnvironment, name: &str) -> Result<Named, TunnelProblem> {
    let team_hosts = match environment.of() {
        FileOf::Person => None,
        FileOf::Team => team_known_hosts(environment.folder())?.map(|text| TeamFile {
            file: environment.folder().join(KNOWN_HOSTS_FILE),
            // As one that differs is not sent, all of it is what they trusted.
            text: trusted_text(&text, &known_hosts_entries(&text)),
        }),
    };
    let own = (environment.folder(), environment.of());
    for (folder, of) in [own, (environment.personal(), FileOf::Person)] {
        let tunnels = folder.join(TUNNELS_DIR);
        if of == FileOf::Team
            && let Some(link) = link_on_the_way(&tunnels)
        {
            return Err(TunnelProblem::Link(link));
        }
        // By their names as they are written, and not as each system tells them apart.
        let found = profiles_in(folder, of);
        let Some(found) = found.into_iter().find(|one| one.name == name) else {
            continue;
        };
        if of == FileOf::Team && is_link(&found.file) {
            return Err(TunnelProblem::Link(found.file));
        }
        let says = found.state;
        return Ok(Named {
            name: found.name,
            says: says.map_err(|problem| TunnelProblem::DoesNotLoad(problem.into()))?,
            of,
            folder: folder.to_path_buf(),
            file: found.file,
            team_hosts,
        });
    }
    Err(TunnelProblem::NotThere)
}

fn missing(field: &str, error: &VariableError) -> TunnelProblem {
    let missing = match error {
        VariableError::Missing { variables } => variables.iter().map(ToString::to_string).collect(),
        VariableError::Unclosed
        | VariableError::NotAVariable { .. }
        | VariableError::InvalidName { .. } => vec!["${…}".to_owned()],
    };
    TunnelProblem::Missing {
        field: field.to_owned(),
        missing,
    }
}

/// A profile that can be gone through, with nothing left to replace.
pub(super) struct Usable {
    named: Named,
    way: ProfileWay,
    identity_files: Vec<Option<PathBuf>>,
    /// Where each password is, and what it is called in the profile.
    proxy_password: Password,
    hop_passwords: Vec<Password>,
}

/// The way that a profile says, when this app can go through all of it.
pub(super) fn way_here(says: &ProfileFile, of: FileOf) -> Result<ProfileWay, TunnelProblem> {
    if of == FileOf::Team
        && let Some(field) = says.programs().into_iter().next()
    {
        return Err(TunnelProblem::RunsAProgram { field });
    }
    let way = says.way_to_open().map_err(|before| TunnelProblem::Before {
        program: before.program,
    })?;
    if way.ssm.is_some() {
        return Err(TunnelProblem::Ssm);
    }
    if way.kubernetes.is_some() {
        return Err(TunnelProblem::Kubernetes);
    }
    Ok(way)
}

/// Whether all of it can be done, before any secret is read for it.
pub(super) fn usable(
    named: Named,
    environment: &OpenEnvironment,
    sources: &SecretSources,
) -> Result<Usable, NotSent> {
    let name = named.name.clone();
    let refused = not_sent(&name);
    let mut way = way_here(&named.says, named.of).map_err(&refused)?;
    let mut texts = texts_mut(&mut way);
    let user = persons_variables(environment, texts.iter().map(|(_, text)| &**text))?;
    for (field, text) in &mut texts {
        let worth = vars::expand(text, &user, sources.environment.as_ref())
            .map_err(|error| refused(missing(field, &error)))?;
        **text = worth.trim().to_owned();
        if text.is_empty() {
            let field = field.clone();
            return Err(refused(TunnelProblem::Empty { field }));
        }
    }
    let files = way.hops.iter().enumerate().map(|(n, hop)| {
        let file = hop.identity_file.as_deref()?;
        let field = || format!("hops.{}.identity_file", n + 1);
        Some(whole(file).ok_or_else(|| TunnelProblem::NotWhole { field: field() }))
    });
    let identity_files = files
        .map(Option::transpose)
        .collect::<Result<_, _>>()
        .map_err(&refused)?;
    let (proxy_password, hop_passwords) = passwords(&named, &way).map_err(&refused)?;
    Ok(Usable {
        named,
        way,
        identity_files,
        proxy_password,
        hop_passwords,
    })
}

type Password = Option<(String, SecretSource)>;

/// Where the passwords of the proxy and of each hop are. Reads none.
fn passwords(named: &Named, way: &ProfileWay) -> Result<(Password, Vec<Password>), TunnelProblem> {
    let from = references_in(&named.folder, named.of).map_err(|error| TunnelProblem::Folder {
        detail: error.to_string(),
    })?;
    let scope: KeychainScope = from.scope();
    let find = |field: String, password: Option<&PasswordRef>, own: String| {
        let Some(password) = password else {
            return Ok(None);
        };
        match secret_source(&password.secret, &from, &own) {
            Ok(source) => Ok(Some((field, source))),
            Err(problem) => Err(TunnelProblem::Reference { field, problem }),
        }
    };
    let proxy = way.proxy.as_ref().and_then(|one| one.password.as_ref());
    let own = scope.proxy_password(&named.name);
    let proxy = find("proxy.password".to_owned(), proxy, own)?;
    let hops = way.hops.iter().enumerate().map(|(n, hop)| {
        let own = scope.hop_password(&named.name, n);
        find(
            format!("hops.{}.password", n + 1),
            hop.password.as_ref(),
            own,
        )
    });
    Ok((proxy, hops.collect::<Result<_, _>>()?))
}

/// The texts that can have variables: not a password, which says where one is, nor a program.
fn texts_mut(way: &mut ProfileWay) -> Vec<(String, &mut String)> {
    let mut texts = Vec::new();
    if let Some(proxy) = &mut way.proxy {
        texts.push(("proxy.host".to_owned(), &mut proxy.host));
        let user = proxy.user.as_mut();
        texts.extend(user.map(|user| ("proxy.user".to_owned(), user)));
    }
    for (n, hop) in way.hops.iter_mut().enumerate() {
        let field = |own: &str| format!("hops.{}.{own}", n + 1);
        texts.push((field("host"), &mut hop.host));
        texts.push((field("user"), &mut hop.user));
        let file = hop.identity_file.as_mut();
        texts.extend(file.map(|file| (field("identity_file"), file)));
    }
    texts
}

/// Where a key is: from the person's own folder, or whole. It would be looked for wherever the
/// app was started.
fn whole(file: &str) -> Option<PathBuf> {
    match file.strip_prefix("~/").or_else(|| file.strip_prefix("~\\")) {
        Some(rest) => Some(home()?.join(rest)),
        None => Some(PathBuf::from(file)).filter(|path| path.is_absolute()),
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// How a file that was chosen is written in a profile: from the person's own folder when it is in
/// it, which is right in their other computers too, or whole.
pub fn from_home(file: &Path) -> String {
    let below = home().and_then(|home| Some(file.strip_prefix(home).ok()?.to_path_buf()));
    let written = match below {
        Some(below) => {
            let parts = below.iter().map(|part| part.to_string_lossy());
            format!("~/{}", parts.collect::<Vec<_>>().join("/"))
        }
        None => file.display().to_string(),
    };
    // A `$` of its own is not a variable.
    written.replace('$', "$$")
}

impl Usable {
    /// Reads its secrets, as far as they can be: the person is asked for the rest when the server
    /// that wants each one does.
    pub fn route(
        self,
        environment: &OpenEnvironment,
        sources: &SecretSources,
    ) -> Result<Route, NotSent> {
        let name = self.named.name.clone();
        self.read(environment, sources).map_err(not_sent(&name))
    }

    fn read(
        self,
        environment: &OpenEnvironment,
        sources: &SecretSources,
    ) -> Result<Route, TunnelProblem> {
        let Named {
            name,
            says,
            file,
            team_hosts,
            ..
        } = self.named;
        // The password, and where what they type can be kept.
        let read = |password: Password| {
            let Some((field, source)) = password else {
                return Ok((None, None));
            };
            match read_secret(&source, &[], sources) {
                Ok(ReadSecret::Found(secret)) => {
                    // One that is refused is asked for, and the new one goes in its place.
                    let entry = match source {
                        SecretSource::Keychain { entry } => Some(entry),
                        SecretSource::Prompt
                        | SecretSource::Env { .. }
                        | SecretSource::OnePassword { .. }
                        | SecretSource::Command { .. } => None,
                    };
                    Ok((Some(theirs(&secret)), entry))
                }
                Ok(ReadSecret::Ask { remember_in }) => Ok((None, remember_in)),
                Err(error) => Err(TunnelProblem::Secret { field, error }),
            }
        };

        let (proxy, proxy_entry) = match &self.way.proxy {
            None => (None, None),
            Some(proxy) => {
                let (password, entry) = read(self.proxy_password)?;
                let spec = ProxySpec {
                    kind: match proxy.kind {
                        ProfileProxyKind::Socks5 => transport::ProxyKind::Socks5,
                        ProfileProxyKind::Socks4 => transport::ProxyKind::Socks4,
                        ProfileProxyKind::Http => transport::ProxyKind::Http,
                    },
                    host: proxy.host.clone(),
                    port: proxy.port,
                    user: proxy.user.clone(),
                    password,
                };
                (Some(spec), entry)
            }
        };
        let mut hops = Vec::new();
        let mut hop_entries = Vec::new();
        let each =
            (self.way.hops.iter()).zip(self.identity_files.into_iter().zip(self.hop_passwords));
        for (hop, (identity_file, password)) in each {
            let (password, entry) = read(password)?;
            hops.push(hop_spec(hop, identity_file, password));
            hop_entries.push(entry);
        }
        let known_hosts = KnownHosts {
            team_files: team_hosts.into_iter().collect(),
            ..KnownHosts::for_user(environment.personal())
        };
        Ok(Route::from(RouteParts {
            id: file.display().to_string(),
            way: Way::Profile { name },
            spec: RouteSpec {
                proxy,
                hops,
                options: options(&says),
                knock: None,
                legacy_algorithms: false,
            },
            says: Some(says),
            revoked: revoked(&known_hosts),
            known_hosts,
            proxy_entry,
            hop_entries,
            keychain: sources.keychain.clone(),
        }))
    }
}

/// What the person's own files say that is revoked. One that cannot be read is told apart from any
/// other: opening the way says what is wrong with it.
fn revoked(known_hosts: &KnownHosts) -> Vec<String> {
    let files = known_hosts.user_file.iter().chain([&known_hosts.app_file]);
    let mut revoked = Vec::new();
    for file in files {
        match std::fs::read_to_string(file) {
            Ok(text) => {
                let entries = known_hosts_entries(&text).into_iter();
                revoked.extend(entries.filter(|entry| entry.starts_with("@revoked")));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => revoked.push(format!("{}: {error}", file.display())),
        }
    }
    revoked
}

fn theirs(secret: &Secret) -> transport::Secret {
    transport::Secret::new(secret.expose())
}

fn hop_spec(
    hop: &ProfileHop,
    identity_file: Option<PathBuf>,
    password: Option<transport::Secret>,
) -> HopSpec {
    let method = |method: &AuthMethod| match method {
        AuthMethod::Agent => transport::AuthMethod::Agent,
        AuthMethod::Key => transport::AuthMethod::Key,
        AuthMethod::Password => transport::AuthMethod::Password,
        AuthMethod::KeyboardInteractive => transport::AuthMethod::KeyboardInteractive,
    };
    HopSpec {
        host: hop.host.clone(),
        port: hop.port.unwrap_or(SSH_PORT),
        user: hop.user.clone(),
        auth: hop.auth.iter().map(method).collect(),
        identity_file,
        certificate: None,
        password,
        command: hop.command.clone(),
    }
}

fn options(says: &ProfileFile) -> ConnectOptions {
    let seconds = |seconds: u32| Duration::from_secs(seconds.into());
    ConnectOptions {
        keepalive_interval: match says.keepalive_interval {
            None => Some(ConnectOptions::DEFAULT_KEEPALIVE_INTERVAL),
            Some(0) => None,
            Some(interval) => Some(seconds(interval)),
        },
        keepalive_count: says
            .keepalive_count
            .unwrap_or(ConnectOptions::DEFAULT_KEEPALIVE_COUNT),
        connect_timeout: says
            .connect_timeout
            .map_or(ConnectOptions::DEFAULT_CONNECT_TIMEOUT, seconds),
    }
}
