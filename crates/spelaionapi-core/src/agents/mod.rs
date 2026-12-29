//! What an agent can do: see the saved requests that the person lets it use, and send one as it is
//! saved. It has nothing until they say so, nobody is asked anything, every call is in the audit
//! before its result is given, and no result holds a secret. The MCP server only passes on what is
//! said here.
//!
//! - `access`: what the person lets agents use, `api/agents.toml`.
//! - `audit`: what they asked for, `api/audit.db`.
//! - `sending`: a send with nobody to look at it, and what is told of its answer.
//!
//! What a request has to pass to be sent is in `environments` (`agent_guard`).

mod access;
mod audit;
mod sending;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use percent_encoding::percent_decode_str;
use serde::Serialize;
use spelaion_files::secret_reading::SecretSources;
use tokio::sync::Semaphore;

use crate::collections::{Folder, ResolveError, around_variables};
use crate::environments::{
    NotForAgent, OpenError, Ready, RequestOf, SavedRequest, Unsent, is_read,
};
use crate::folders::{Folders, Placed};
use crate::known_secrets::HIDDEN;
use crate::problem::FileProblem;
use crate::proxy::{PersonsProxy, SystemProxy};
use crate::secrets::Hiding;
use crate::send::{Draft, SendError, address_with};
use crate::settings::load_settings;
use crate::trust::TrustedFolders;
use access::Access;

pub use access::ACCESS_FILE;
pub use audit::{AUDIT_FILE, Asked, Audit, AuditError, Call, CallEnd};
pub use sending::{Answered, BodyTold, Followed, Stopped};

/// The requests that one list has.
const MOST_LISTED: usize = 100;
/// The letters of a name or an address in it.
const MOST_SHOWN: usize = 500;
/// How many requests are on their way at once.
const MOST_AT_ONCE: usize = 4;

/// What a call can take.
#[derive(Debug, Clone, Copy)]
pub struct AgentLimits {
    /// To read its secrets and its files.
    pub preparing: Duration,
    /// From the first connection to the end of the answer, also of a stream.
    pub sending: Duration,
    /// Bytes of an answer, as they come, and of its body once it is decoded. One with more is
    /// stopped.
    pub received: u64,
    /// Bytes of its body that are told.
    pub body: usize,
}

impl Default for AgentLimits {
    fn default() -> Self {
        Self {
            preparing: Duration::from_secs(60),
            sending: Duration::from_secs(60),
            received: 32 * 1024 * 1024,
            body: 64 * 1024,
        }
    }
}

/// Why an agent was not given what it asked for. It holds no secret.
#[derive(Debug, thiserror::Error)]
pub enum Refused {
    /// The same whether it is not there or the person did not let agents use it: an agent does
    /// not learn what there is.
    #[error(
        "there is no such request in that environment, or the person has not let agents use it \
         there"
    )]
    NotAllowed,
    #[error("what agents may use could not be read, so they may use nothing: {0}")]
    Access(FileProblem),
    #[error("the request does not load: {0}")]
    Request(FileProblem),
    #[error("the environment does not load: {0}")]
    Environment(FileProblem),
    #[error("what the request's folders give could not be read: {0}")]
    Folder(#[from] ResolveError),
    #[error("it was not sent: {0}")]
    NotSent(#[from] NotForAgent),
    #[error("it was not sent: preparing it took too long")]
    SlowToPrepare,
    #[error("{0}")]
    Failed(Box<SendError>),
    #[error("{0}")]
    Stopped(Stopped),
    #[error("{0}")]
    Arguments(String),
    /// Nothing is done without it.
    #[error("nothing was done, because it could not be recorded. {0}")]
    Audit(AuditError),
    /// Nor told.
    #[error("it was done, and what came of it is not told, because it could not be recorded. {0}")]
    NotAudited(AuditError),
    #[error("something went wrong in SpelaionAPI")]
    Broken,
}

impl Refused {
    fn end(&self) -> CallEnd {
        let detail = self.to_string();
        match self {
            Self::Failed(_) | Self::Stopped(_) => CallEnd::Failed { detail },
            Self::NotAllowed
            | Self::Access(_)
            | Self::Request(_)
            | Self::Environment(_)
            | Self::Folder(_)
            | Self::NotSent(_)
            | Self::SlowToPrepare
            | Self::Arguments(_)
            | Self::Audit(_)
            | Self::NotAudited(_)
            | Self::Broken => CallEnd::Refused { detail },
        }
    }
}

/// Which of the requests an agent wants to see.
#[derive(Debug, Clone, Default)]
pub struct ListRequests {
    /// Only the ones whose id starts with this folder's.
    pub inside: Option<String>,
    /// The last id of the list before.
    pub after: Option<String>,
}

/// The saved requests that agents can use, in the order of their ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listing {
    pub requests: Vec<ListedRequest>,
    /// Where the next list starts, when there is more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedRequest {
    pub id: String,
    pub name: String,
    pub method: String,
    /// As it is written, with its variables and without what may be secret.
    pub address: String,
    /// The ones that it can be sent in.
    pub environments: Vec<ListedEnvironment>,
    /// Whether an agent can send it: it only reads.
    pub sendable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListedEnvironment {
    pub id: String,
    pub name: String,
}

/// What agents ask the core for, for one person. It needs a tokio runtime with time.
pub struct Agents {
    personal: PathBuf,
    sources: SecretSources,
    system: Arc<dyn SystemProxy>,
    limits: AgentLimits,
    audit: Arc<Audit>,
    turns: Semaphore,
}

impl Agents {
    /// Over the personal folder `personal`, with the proxy that its settings say or that the
    /// `system` does. Without its audit there is nothing.
    pub fn open(
        personal: &Path,
        sources: SecretSources,
        system: Arc<dyn SystemProxy>,
        limits: AgentLimits,
    ) -> Result<Self, AuditError> {
        Ok(Self {
            personal: personal.to_path_buf(),
            sources,
            system,
            limits,
            audit: Arc::new(Audit::open(personal)?),
            turns: Semaphore::new(MOST_AT_ONCE),
        })
    }

    /// The saved requests that agents can use now.
    pub async fn list(&self, asked: Asked, sought: ListRequests) -> Result<Listing, Refused> {
        let personal = self.personal.clone();
        let work = async {
            let listing = blocking(move || listing(&personal, &sought)).await??;
            Ok((listing, CallEnd::Listed))
        };
        self.audited(asked, work).await
    }

    /// Sends, once, the saved request that `asked` names in the environment that it names.
    pub async fn send(&self, asked: Asked) -> Result<Answered, Refused> {
        let (request, environment) = (asked.request.clone(), asked.environment.clone());
        let work = async {
            let (Some(request), Some(environment)) = (request, environment) else {
                return Err(Refused::NotAllowed);
            };
            let _turn = self.turns.acquire().await.map_err(|_| Refused::Broken)?;
            let (personal, sources) = (self.personal.clone(), self.sources.clone());
            let whole = self.limits.sending;
            let system = self.system.clone();
            let preparing = blocking(move || {
                // Read each time, as the app does. If it does not load, nothing is sent.
                let says = load_settings(&personal).ok().map(|says| says.proxy);
                let proxy = PersonsProxy::new(says, system);
                prepared(&personal, &request, &environment, proxy, whole, &sources)
            });
            // What is ready late is dropped, and nothing of it is sent.
            let ready = tokio::time::timeout(self.limits.preparing, preparing).await;
            let ready = ready.map_err(|_| Refused::SlowToPrepare)???;
            let answered = sending::send(ready, self.limits).await?;
            let status = answered.status;
            Ok((answered, CallEnd::Answered { status }))
        };
        self.audited(asked, work).await
    }

    /// A call that asks for nothing that there is: `why` goes to the audit too.
    pub async fn refuse(&self, asked: Asked, why: String) -> Refused {
        let work = async { Err::<((), CallEnd), _>(Refused::Arguments(why)) };
        match self.audited(asked, work).await {
            Ok(()) => Refused::Broken,
            Err(refused) => refused,
        }
    }

    /// Does `work` once the audit has what was asked, and gives its result once it has the end.
    async fn audited<T>(
        &self,
        asked: Asked,
        work: impl Future<Output = Result<(T, CallEnd), Refused>>,
    ) -> Result<T, Refused> {
        let audit = self.audit.clone();
        let id = blocking(move || audit.begin(&asked)).await?;
        let id = id.map_err(Refused::Audit)?;
        let (result, end) = match work.await {
            Ok((result, end)) => (Ok(result), end),
            Err(refused) => {
                let end = refused.end();
                (Err(refused), end)
            }
        };
        let audit = self.audit.clone();
        let kept = blocking(move || audit.end(id, &end)).await?;
        kept.map_err(Refused::NotAudited)?;
        result
    }
}

/// What waits for the disk or for another program, out of the runtime's threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Refused> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|_| Refused::Broken)
}

fn listing(personal: &Path, sought: &ListRequests) -> Result<Listing, Refused> {
    let access = Access::load(personal).map_err(Refused::Access)?;
    let folders = Folders::new(personal);
    let environments = folders.load_environments();
    let mut names = BTreeMap::new();
    let own = environments.own.environments.iter();
    names.extend(own.map(|one| (one.id.clone(), shown(one.name()))));
    for (team, theirs) in &environments.teams {
        let theirs = theirs.environments.iter();
        names.extend(theirs.map(|one| (team.id_of(&one.id), shown(one.name()))));
    }

    let mut requests = Vec::new();
    let mut add = |folder: &Folder, id_of: &dyn Fn(&str) -> String| {
        each_request(folder, &mut |entry| {
            let id = id_of(&entry.id);
            let Ok(says) = &entry.content else { return };
            let environments = access.environments(&id).filter_map(|one| {
                Some(ListedEnvironment {
                    id: one.to_owned(),
                    name: names.get(one)?.clone(),
                })
            });
            let environments: Vec<_> = environments.collect();
            if !environments.is_empty() {
                let address = address_with(&says.url, &says.query);
                requests.push(ListedRequest {
                    name: shown(entry.name()),
                    method: shown(&says.method),
                    address: shown(&without_keys(&Hiding::new(HIDDEN).address(&address))),
                    environments,
                    sendable: is_read(&says.method),
                    id,
                });
            }
        });
    };
    let all = folders.load_requests();
    for folder in &all.own.collections {
        add(folder, &|id| id.to_owned());
    }
    for (team, theirs) in &all.teams {
        for folder in &theirs.collections {
            add(folder, &|id| team.id_of(id));
        }
    }

    let is_sought = |id: &str| {
        let inside = sought
            .inside
            .as_deref()
            .map(|one| one.trim_end_matches('/'));
        let after = sought.after.as_deref();
        inside.is_none_or(|one| {
            id.strip_prefix(one)
                .is_some_and(|rest| rest.starts_with('/'))
        }) && after.is_none_or(|after| id > after)
    };
    requests.retain(|one| is_sought(&one.id));
    requests.sort_by(|one, other| one.id.cmp(&other.id));
    let has_more = requests.len() > MOST_LISTED;
    requests.truncate(MOST_LISTED);
    Ok(Listing {
        next: requests
            .last()
            .filter(|_| has_more)
            .map(|one| one.id.clone()),
        requests,
    })
}

fn each_request(folder: &Folder, work: &mut dyn FnMut(&crate::collections::RequestEntry)) {
    for one in &folder.requests {
        work(one);
    }
    for one in &folder.folders {
        each_request(one, work);
    }
}

/// The saved request `id`, with all that it is sent with. The files are read again each time: what
/// the person takes back is not there at the next call.
fn prepared(
    personal: &Path,
    id: &str,
    environment: &str,
    proxy: PersonsProxy,
    whole: Duration,
    sources: &SecretSources,
) -> Result<Ready, Refused> {
    let access = Access::load(personal).map_err(Refused::Access)?;
    if !access.allows(id, environment) {
        return Err(Refused::NotAllowed);
    }
    let folders = Folders::new(personal);
    // Among the ones that there are, and never by a path that the agent wrote.
    let all = folders.load_requests();
    let entry = all.request(id).ok_or(Refused::NotAllowed)?;
    let environment = folders
        .open_environment(environment)
        .map_err(|error| match error {
            OpenError::NoEnvironment { .. } => Refused::NotAllowed,
            OpenError::DoesNotLoad(problem) => Refused::Environment(problem),
        })?;
    let says = entry.content.clone().map_err(Refused::Request)?;
    let (inside, _) = id.rsplit_once('/').ok_or(Refused::NotAllowed)?;
    let unsent = Unsent {
        draft: Draft::of(&says),
        given: Some(folders.given_in(inside)?),
        environment: Some(environment),
        request: RequestOf::Saved(Box::new(SavedRequest {
            // Its folder says of which team it is.
            id: Placed::read(id).id,
            says,
        })),
        trusted: Some(TrustedFolders::new(personal)),
        proxy,
    };
    Ok(unsent.prepare_for_agent(whole, sources)?)
}

/// `address` without what may be a key in its path: `https://a.test/bot123:x/getMe`, or the hook of
/// a chat. The person sees it, as it is their file. It errs on the side of hiding: to send a
/// request its id is enough.
fn without_keys(address: &str) -> String {
    let hide = |text: &str| if is_a_key(text) { HIDDEN } else { text }.to_owned();
    in_path(address, hide)
}

/// What `without_keys` hides of `address`, to look for it in what comes back. Also what a key is
/// made of: a server can say `bot123:x` or only `x`.
fn keys_in(address: &str) -> Vec<String> {
    let mut keys = Vec::new();
    in_path(address, |text| {
        let says = percent_decode_str(text).decode_utf8_lossy();
        if is_a_key(text) {
            keys.push(text.to_owned());
            keys.push(says.clone().into_owned());
            let parts = says.split([':', '=', ';', ',']).filter(|one| is_a_key(one));
            keys.extend(parts.map(str::to_owned));
        }
        String::new()
    });
    keys
}

fn is_a_key(text: &str) -> bool {
    /// Shorter ones cannot be told from a word.
    const SHORTEST: usize = 16;
    let has = |is_one: fn(&char) -> bool| text.chars().any(|c| is_one(&c));
    text.chars().count() >= SHORTEST
        && (has(char::is_ascii_digit)
            || has(char::is_ascii_uppercase) && has(char::is_ascii_lowercase))
}

/// `address` with each part of its path, but its variables, as `write` leaves it.
fn in_path(address: &str, mut write: impl FnMut(&str) -> String) -> String {
    let (path, query) = address.split_at(address.find(['?', '#']).unwrap_or(address.len()));
    // Its server is no secret.
    let start = path.find("://").map_or(0, |at| at + 3);
    let start = path[start..]
        .find(['/', '\\'])
        .map_or(path.len(), |at| start + at);
    let mut now = path[..start].to_owned();
    for part in path[start..].split_inclusive(['/', '\\']) {
        let own = part.trim_end_matches(['/', '\\']);
        now.push_str(&around_variables(own, &mut write));
        now.push_str(&part[own.len()..]);
    }
    now + query
}

fn shown(text: &str) -> String {
    shortened(text, MOST_SHOWN)
}

/// The first `most` letters of `text`, in one line.
fn shortened(text: &str, most: usize) -> String {
    let one_line = |letter: char| if letter.is_control() { ' ' } else { letter };
    let mut letters = text.chars();
    let mut short: String = letters.by_ref().take(most).map(one_line).collect();
    if letters.next().is_some() {
        short.push('…');
    }
    short
}
