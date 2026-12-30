//! A request with what its folders give it (ADR-002), and the file each value is from. Variables
//! are not replaced here: `{{base_url}}` is still written so.

use std::path::PathBuf;
use std::sync::Arc;

use spelaion_files::FileOf;

use super::guard::{Beside, is_same_host, is_same_server};
use super::model::{Auth, FolderDefaults, OnlyHttp, Options, Request, Row};
use super::tree::{Collections, Defaults};
use crate::made_up::MadeUp;
use crate::problem::FileProblem;
use crate::secrets::{is_secret_name, may_have_secret};
use crate::trust::Vetted;

/// Where a value is from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    Request {
        file: PathBuf,
    },
    Folder(Arc<FolderOrigin>),
    /// No file says it.
    Default,
}

/// A `_folder.toml` that gives a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderOrigin {
    pub file: PathBuf,
    /// The one of this folder: its own or the nearest above it. A secret this folder gives goes
    /// nowhere else, whatever `base_url` the request ends up with: the send makes sure.
    pub base_url: Option<String>,
}

impl Origin {
    pub fn file(&self) -> Option<PathBuf> {
        match self {
            Self::Request { file } => Some(file.clone()),
            Self::Folder(folder) => Some(folder.file.clone()),
            Self::Default => None,
        }
    }
}

/// A value and where it is from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved<T> {
    pub value: T,
    pub origin: Origin,
}

/// A request with what its folders give it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRequest {
    pub id: String,
    pub file: PathBuf,
    /// As its file says. Its method, url, path, query and body are from there alone; the rest is
    /// in the fields below, with what the folders give.
    pub request: Request,
    /// What `url` goes after. `None` when `url` is whole.
    pub base_url: Option<Resolved<String>>,
    /// The ones that are sent, from the outermost folder in. A disabled row is not here, nor
    /// what it turns off.
    pub headers: Vec<Resolved<Row>>,
    pub auth: Resolved<Auth>,
    pub options: ResolvedOptions,
}

/// [`Options`], each from its own file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedOptions {
    /// In seconds.
    pub connect_timeout: Resolved<Option<u32>>,
    /// In seconds.
    pub timeout: Resolved<Option<u32>>,
    pub follow_redirects: Resolved<bool>,
    /// How many are followed. `None`: as many as the app follows.
    pub max_redirects: Resolved<Option<u32>>,
    /// The only version that is spoken. `None`: the one that is agreed with the server.
    pub http_version: Resolved<Option<OnlyHttp>>,
    pub send_cookies: Resolved<bool>,
    pub accept_cookies: Resolved<bool>,
}

/// Why a request cannot be sent, before any variable is looked at.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("there is no request `{id}`")]
    NoRequest { id: String },
    #[error("there is no folder `{id}`")]
    NoFolder { id: String },
    #[error("{0}")]
    Request(FileProblem),
    /// Nothing below it is sent: what it would give is not known.
    #[error("a folder it is in does not load: {0}")]
    Folder(FileProblem),
    #[error("{}: `url` starts with `/`, and no folder has a `base_url`", file.display())]
    NoBaseUrl { file: PathBuf },
    /// Two that say who sends it.
    #[error(
        "a header of {} says who sends it, and so does `[auth]` of {}: only one of them can",
        header.display(), auth.display()
    )]
    TwoCredentials { header: PathBuf, auth: PathBuf },
}

impl Collections {
    /// The request `id` with what its folders give it.
    pub fn resolve(&self, id: &str) -> Result<ResolvedRequest, ResolveError> {
        let (folders, entry) = self
            .find(id)
            .ok_or_else(|| ResolveError::NoRequest { id: id.to_owned() })?;
        let mut given = Inherited::default();
        for folder in folders {
            given.by(&folder.defaults)?;
        }
        let request = entry.content.clone().map_err(ResolveError::Request)?;
        given.into_request(id, entry.file.clone(), request)
    }
}

/// What the folders so far give, from the outside in.
#[derive(Debug, Clone, Default)]
pub struct Inherited {
    base_url: Option<Resolved<String>>,
    /// Disabled ones too: they turn off the ones before them.
    headers: Vec<Resolved<Row>>,
    auth: Option<Resolved<Auth>>,
    connect_timeout: Option<Resolved<u32>>,
    timeout: Option<Resolved<u32>>,
    follow_redirects: Option<Resolved<bool>>,
    max_redirects: Option<Resolved<u32>>,
    http_version: Option<Resolved<OnlyHttp>>,
    send_cookies: Option<Resolved<bool>>,
    accept_cookies: Option<Resolved<bool>>,
    /// Where it is given: `None` in no folder.
    beside: Option<Beside>,
    /// What each of those folders says, as it was read: what trust is decided on.
    pub(super) levels: Levels,
}

/// What each folder that a request is in says, by its id, from the outside in. `None`: it has no
/// `_folder.toml`.
pub(crate) type Levels = Vec<(String, Option<FolderDefaults>)>;

/// The nearest one wins.
fn give<T: Clone>(given: &mut Option<Resolved<T>>, value: Option<&T>, origin: &Origin) {
    if let Some(value) = value {
        *given = Some(Resolved {
            value: value.clone(),
            origin: origin.clone(),
        });
    }
}

/// What a request that is in no file yet is sent with.
pub(crate) struct Together {
    /// What an address that starts with `/` goes after.
    pub base_url: Option<String>,
    /// The ones that are sent.
    pub headers: Vec<Row>,
    /// For each of those, the file of the folder that gives it; `None`, the request has it.
    pub header_files: Vec<Option<PathBuf>>,
    pub auth: Auth,
    /// The same, of the authentication.
    pub auth_file: Option<PathBuf>,
    /// What a folder gives that may be secret, among those headers and as the authentication.
    pub credentials: Vec<GivenCredential>,
    /// The `base_url` of each folder that gives one of those headers, or the authentication.
    pub own_servers: Vec<String>,
    pub beside: Option<Beside>,
    /// In seconds.
    pub connect_timeout: Option<u32>,
    /// In seconds.
    pub timeout: Option<u32>,
    /// Whether an answer that points somewhere else is followed.
    pub follows: bool,
    /// How many are, when it says it.
    pub max_redirects: Option<u32>,
    /// The only version that is spoken.
    pub http_version: Option<OnlyHttp>,
    /// Whether the environment's cookies go.
    pub sends_cookies: bool,
    /// Whether the ones that an answer sets are taken.
    pub accepts_cookies: bool,
}

/// What may be secret, given by a folder: a header, or the authentication.
pub(crate) struct GivenCredential {
    /// The header's or the parameter's.
    pub name: String,
    /// By whom, and for which server.
    pub folder: Arc<FolderOrigin>,
    /// Each `Host` that goes with it, but its own folder's: who gives it says where it goes.
    hosts: Vec<String>,
}

impl GivenCredential {
    /// Whether what is sent to `address` may have it (ADR-002). `replace` gives a value with
    /// its variables replaced; `None` when one of them has no value: it is for nobody then.
    pub fn is_for(&self, address: &str, replace: impl Fn(&str) -> Option<String>) -> bool {
        let own = self.folder.base_url.as_deref().and_then(&replace);
        let is_its_host =
            |host: &String| replace(host).is_some_and(|host| is_same_host(&host, own.as_deref()));
        is_same_server(address, own.as_deref()) && self.hosts.iter().all(is_its_host)
    }

    pub fn is_for_its_host(&self) -> bool {
        let own = self.folder.base_url.as_deref();
        self.hosts.iter().all(|host| is_same_host(host, own))
    }
}

impl Inherited {
    /// Where the request is.
    pub(crate) fn beside(&self) -> Option<&Beside> {
        self.beside.as_ref()
    }

    /// What an address that starts with `/` goes after.
    pub(crate) fn base_url(&self) -> Option<&str> {
        self.base_url.as_ref().map(|base| base.value.as_str())
    }

    pub(crate) fn levels(&self) -> &Levels {
        &self.levels
    }

    /// Its folders are as they were trusted, and its files are to be as `vetted` says.
    pub(crate) fn vetted(&mut self, vetted: Arc<Vetted>) {
        if let Some(beside) = &mut self.beside {
            beside.vetted = Some(vetted);
        }
    }

    /// Not when they are a team's and nobody has looked at whether they are trusted.
    pub(crate) fn can_be_sent(&self) -> bool {
        self.beside.as_ref().is_none_or(|beside| match beside.of {
            FileOf::Person => true,
            FileOf::Team => beside.vetted.is_some(),
        })
    }

    /// How the folders say who sends, and which one does; `None` when none says it.
    pub fn auth(&self) -> Option<&Resolved<Auth>> {
        self.auth.as_ref()
    }

    /// How long the folders give to open the connection, in seconds, and which one does; `None`
    /// when none says it.
    pub fn connect_timeout(&self) -> Option<&Resolved<u32>> {
        self.connect_timeout.as_ref()
    }

    /// The same, of the whole send.
    pub fn timeout(&self) -> Option<&Resolved<u32>> {
        self.timeout.as_ref()
    }

    /// Whether the folders say that redirects are followed, and which one does; `None` when none
    /// says it.
    pub fn follow_redirects(&self) -> Option<&Resolved<bool>> {
        self.follow_redirects.as_ref()
    }

    /// How many the folders say that are followed, the same way.
    pub fn max_redirects(&self) -> Option<&Resolved<u32>> {
        self.max_redirects.as_ref()
    }

    /// The only version of HTTP that the folders say that is spoken.
    pub fn http_version(&self) -> Option<&Resolved<OnlyHttp>> {
        self.http_version.as_ref()
    }

    /// Whether the folders say that the environment's cookies go.
    pub fn send_cookies(&self) -> Option<&Resolved<bool>> {
        self.send_cookies.as_ref()
    }

    /// Whether the folders say that the cookies that an answer sets are taken.
    pub fn accept_cookies(&self) -> Option<&Resolved<bool>> {
        self.accept_cookies.as_ref()
    }

    /// With what `making` makes up in what the folders give, but for what cannot be: it is told
    /// when it is sent.
    pub(crate) fn made_up(&mut self, making: &mut MadeUp) {
        if let Some(base) = &mut self.base_url {
            base.value = making.in_address(&base.value);
        }
        for header in &mut self.headers {
            making.in_header(&mut header.value);
        }
        if let Some(auth) = &mut self.auth {
            making.in_auth(&mut auth.value);
        }
    }

    pub(super) fn in_folder(beside: Beside) -> Self {
        Self {
            beside: Some(beside),
            ..Self::default()
        }
    }

    pub(super) fn by(&mut self, defaults: &Defaults) -> Result<(), ResolveError> {
        match defaults {
            Defaults::None => {}
            Defaults::Loaded { file, says } => self.by_folder(file.clone(), says),
            Defaults::Broken(problem) => return Err(ResolveError::Folder(problem.clone())),
        }
        Ok(())
    }

    /// With what a request in a tab says. `has_secret` says whether a value has a variable that
    /// is a secret: what its name does not tell.
    pub(crate) fn with(
        mut self,
        headers: &[Row],
        auth: Option<&Auth>,
        options: &Options,
        has_secret: impl Fn(&str) -> bool,
    ) -> Together {
        self.by_level(headers, auth, options, &Origin::Default);
        self.headers.retain(|header| header.value.enabled);
        let hosts_but_of = |folder: &Arc<FolderOrigin>| {
            let is_other = |header: &&Resolved<Row>| {
                let is_own =
                    matches!(&header.origin, Origin::Folder(own) if Arc::ptr_eq(own, folder));
                header.value.name.eq_ignore_ascii_case("host") && !is_own
            };
            let others = self.headers.iter().filter(is_other);
            others
                .map(|header| header.value.value.clone().unwrap_or_default())
                .collect()
        };
        let of_the_auth = self.auth.as_ref().and_then(|auth| {
            let (Origin::Folder(folder), name) = (&auth.origin, auth.value.credential_name()?)
            else {
                return None;
            };
            Some(GivenCredential {
                name: name.to_owned(),
                folder: folder.clone(),
                hosts: hosts_but_of(folder),
            })
        });
        let credentials = self
            .headers
            .iter()
            .filter_map(|Resolved { value: row, origin }| {
                let Origin::Folder(folder) = origin else {
                    return None;
                };
                let value = row.value.as_deref().unwrap_or_default();
                let is_one = is_secret_name(&row.name)
                    || may_have_secret(&row.name, value)
                    || has_secret(value);
                (is_one && !value.is_empty()).then(|| GivenCredential {
                    name: row.name.clone(),
                    folder: folder.clone(),
                    hosts: hosts_but_of(folder),
                })
            })
            .chain(of_the_auth)
            .collect();
        let own_server = |origin: &Origin| match origin {
            Origin::Folder(folder) => folder.base_url.clone(),
            Origin::Request { .. } | Origin::Default => None,
        };
        let origins = self.headers.iter().map(|header| &header.origin);
        let origins = origins.chain(self.auth.iter().map(|auth| &auth.origin));
        Together {
            own_servers: origins.filter_map(own_server).collect(),
            header_files: (self.headers.iter())
                .map(|header| header.origin.file())
                .collect(),
            auth_file: self.auth.as_ref().and_then(|auth| auth.origin.file()),
            base_url: self.base_url.map(|base| base.value),
            headers: self
                .headers
                .into_iter()
                .map(|header| header.value)
                .collect(),
            credentials,
            beside: self.beside,
            auth: self.auth.map_or(Auth::None, |auth| auth.value),
            connect_timeout: self.connect_timeout.map(|given| given.value),
            timeout: self.timeout.map(|given| given.value),
            follows: self.follow_redirects.is_none_or(|given| given.value),
            max_redirects: self.max_redirects.map(|given| given.value),
            http_version: self.http_version.map(|given| given.value),
            sends_cookies: self.send_cookies.is_none_or(|given| given.value),
            accepts_cookies: self.accept_cookies.is_none_or(|given| given.value),
        }
    }

    /// What a folder gives that says only where its requests go.
    #[cfg(test)]
    pub(crate) fn of_base_url(base_url: &str) -> Self {
        let mut given = Self::default();
        let says = FolderDefaults {
            base_url: Some(base_url.to_owned()),
            ..FolderDefaults::default()
        };
        given.by_folder(PathBuf::new(), &says);
        given
    }

    fn by_folder(&mut self, file: PathBuf, says: &FolderDefaults) {
        let above = self.base_url.as_ref().map(|base| base.value.clone());
        let origin = Origin::Folder(Arc::new(FolderOrigin {
            file,
            base_url: says.base_url.clone().or(above),
        }));
        give(&mut self.base_url, says.base_url.as_ref(), &origin);
        self.by_level(&says.headers, says.auth.as_ref(), &says.options, &origin);
    }

    /// What a folder and a request both have.
    fn by_level(&mut self, headers: &[Row], auth: Option<&Auth>, options: &Options, from: &Origin) {
        // Every row of a name goes at once: a level can have several of its own.
        self.headers.retain(|given| {
            !headers
                .iter()
                .any(|row| row.name.eq_ignore_ascii_case(&given.value.name))
        });
        self.headers.extend(headers.iter().map(|row| Resolved {
            value: row.clone(),
            origin: from.clone(),
        }));
        give(&mut self.auth, auth, from);
        let Options {
            connect_timeout,
            timeout,
            follow_redirects,
            max_redirects,
            http_version,
            send_cookies,
            accept_cookies,
        } = options;
        give(&mut self.connect_timeout, connect_timeout.as_ref(), from);
        give(&mut self.timeout, timeout.as_ref(), from);
        give(&mut self.follow_redirects, follow_redirects.as_ref(), from);
        give(&mut self.max_redirects, max_redirects.as_ref(), from);
        give(&mut self.http_version, http_version.as_ref(), from);
        give(&mut self.send_cookies, send_cookies.as_ref(), from);
        give(&mut self.accept_cookies, accept_cookies.as_ref(), from);
    }

    fn into_request(
        mut self,
        id: &str,
        file: PathBuf,
        request: Request,
    ) -> Result<ResolvedRequest, ResolveError> {
        let origin = Origin::Request { file: file.clone() };
        self.by_level(
            &request.headers,
            request.auth.as_ref(),
            &request.options,
            &origin,
        );
        let base_url = if request.url.starts_with('/') {
            let missing = || ResolveError::NoBaseUrl { file: file.clone() };
            Some(self.base_url.ok_or_else(missing)?)
        } else {
            None
        };
        let headers: Vec<Resolved<Row>> = self
            .headers
            .into_iter()
            .filter(|header| header.value.enabled)
            .collect();
        let auth = self.auth.unwrap_or(Resolved {
            value: Auth::None,
            origin: Origin::Default,
        });
        let written = headers
            .iter()
            .find(|header| auth.value.is_said_by(&header.value.name));
        if let Some(header) = written
            && let (Some(header), Some(auth)) = (header.origin.file(), auth.origin.file())
        {
            return Err(ResolveError::TwoCredentials { header, auth });
        }
        Ok(ResolvedRequest {
            id: id.to_owned(),
            file,
            request,
            base_url,
            headers,
            auth,
            options: ResolvedOptions {
                connect_timeout: optional(self.connect_timeout),
                timeout: optional(self.timeout),
                follow_redirects: or_yes(self.follow_redirects),
                max_redirects: optional(self.max_redirects),
                http_version: optional(self.http_version),
                send_cookies: or_yes(self.send_cookies),
                accept_cookies: or_yes(self.accept_cookies),
            },
        })
    }
}

fn or_yes(given: Option<Resolved<bool>>) -> Resolved<bool> {
    given.unwrap_or(Resolved {
        value: true,
        origin: Origin::Default,
    })
}

fn optional<T>(given: Option<Resolved<T>>) -> Resolved<Option<T>> {
    match given {
        Some(Resolved { value, origin }) => Resolved {
            value: Some(value),
            origin,
        },
        None => Resolved {
            value: None,
            origin: Origin::Default,
        },
    }
}
