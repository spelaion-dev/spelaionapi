//! What an agent can do: see the saved requests that the person lets it use, and send one as it is
//! saved. It has nothing until they say so, nobody is asked anything, every call is in the audit
//! before its result is given, and no result holds a secret. The MCP server only passes on what is
//! said here.
//!
//! - `access`: what the person lets agents use, `api/agents.toml`.
//! - `audit`: what they asked for, `api/audit.db`.
//! - `keys`: what may be a key in an address.
//! - `places`: where the person's files are, which is not told.
//! - `sending`: a send with nobody to look at it, and what is told of its answer.
//!
//! What a request has to pass to be sent is in `environments` (`agent_guard`).

mod access;
mod audit;
mod places;
mod sending;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Serialize;
use spelaion_files::secret_reading::SecretSources;
use tokio::sync::Semaphore;
use tokio::time::Instant;

use crate::collections::{Folder, ResolveError};
use crate::environments::{
    NotForAgent, OpenError, Ready, RequestOf, SavedRequest, Unsent, is_read,
};
use crate::folders::{Folders, Placed};
use crate::known_secrets::HIDDEN;
use crate::problem::FileProblem;
use crate::proxy::{PersonsProxy, SystemProxy};
use crate::secrets::Hiding;
use crate::secrets::keys::without_keys;
use crate::send::{Draft, SendError, address_with};
use crate::settings::load_settings;
use crate::trust::TrustedFolders;
use crate::unseen::is_unseen;
use access::Access;
use places::Places;

pub use access::ACCESS_FILE;
pub(crate) use access::NamesOfAgents;
pub use audit::{AUDIT_FILE, Asked, Audit, AuditError, Call, CallEnd, calls};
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
    /// How many calls can come together. The ones after them wait.
    pub calls: u32,
    /// How often there is room for one more.
    pub every: Duration,
}

impl Default for AgentLimits {
    fn default() -> Self {
        Self {
            preparing: Duration::from_secs(60),
            sending: Duration::from_secs(60),
            received: 32 * 1024 * 1024,
            body: 64 * 1024,
            calls: 60,
            every: Duration::from_secs(1),
        }
    }
}

/// Why an agent was not given what it asked for, and how it is told: its text has no path of the
/// person's, nor the proxy or the SSH servers that they go by. The audit has them.
#[derive(Debug, thiserror::Error)]
#[error("{said}")]
pub struct Refusal {
    pub why: Box<Refused>,
    said: String,
}

/// Why an agent was not given what it asked for. It holds no secret. An agent is told it as its
/// [`Refusal`] says it.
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
    #[error(
        "the agent's program cancelled it. If it was already on its way, the server may have \
         received the request"
    )]
    Cancelled,
    #[error("{0}")]
    Arguments(String),
    /// Nothing is done without it.
    #[error("nothing was done, because it could not be recorded. {0}")]
    Audit(AuditError),
    /// Nor told.
    #[error("it was done, and what came of it is not told, because it could not be recorded. {0}")]
    NotAudited(AuditError),
    /// Something of this program, before anything was sent.
    #[error("something went wrong in SpelaionAPI")]
    Broken,
    /// And after it.
    #[error(
        "what came of sending it cannot be told: something went wrong in SpelaionAPI. The server may \
         have received the request"
    )]
    NotTold,
}

impl Refused {
    fn end(&self) -> CallEnd {
        let detail = self.to_string();
        match self {
            Self::Failed(_) | Self::Stopped(_) | Self::Cancelled | Self::NotTold => {
                CallEnd::Failed { detail }
            }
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
    pace: Pace,
}

/// How often the server can be called. Each call stays in the audit, so with no limit an agent
/// could fill the disk.
struct Pace {
    /// Of the first one that waits. The others wait for it, in the order that they came.
    first: Semaphore,
    /// When all the room that was taken is there again.
    free: Mutex<Instant>,
}

impl Pace {
    /// Waits until there is room for one call, and takes it. Who leaves before takes none.
    async fn turn(&self, limits: AgentLimits) -> Result<(), Refused> {
        let _first = self.first.acquire().await.map_err(|_| Refused::Broken)?;
        let free = || self.free.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        let then = now.max(*free()) + limits.every;
        let at_once = limits.every * limits.calls.max(1);
        tokio::time::sleep(then.duration_since(now).saturating_sub(at_once)).await;
        *free() = then;
        Ok(())
    }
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
            pace: Pace {
                first: Semaphore::new(1),
                free: Mutex::new(Instant::now()),
            },
        })
    }

    /// The saved requests that agents can use now. If `cancelled` ends while it waits for its turn,
    /// it is not done.
    pub async fn list(
        &self,
        asked: Asked,
        sought: ListRequests,
        cancelled: impl Future<Output = ()>,
    ) -> Result<Listing, Refusal> {
        let personal = self.personal.clone();
        let work = async {
            let listing = blocking(move || listing(&personal, &sought)).await??;
            Ok((listing, CallEnd::Listed))
        };
        self.turn(cancelled).await?;
        self.audited(asked, work).await
    }

    /// Sends, once, the saved request that `asked` names in the environment that it names. It is
    /// stopped if `cancelled` ends, or if the person takes back what they let agents use.
    pub async fn send(
        &self,
        asked: Asked,
        cancelled: impl Future<Output = ()>,
    ) -> Result<Answered, Refusal> {
        let (request, environment) = (asked.request.clone(), asked.environment.clone());
        let work = async {
            let (Some(request), Some(environment)) = (request, environment) else {
                return Err(Refused::NotAllowed);
            };
            let _turn = self.turns.acquire().await.map_err(|_| Refused::Broken)?;
            let (personal, sources) = (self.personal.clone(), self.sources.clone());
            let whole = self.limits.sending;
            let system = self.system.clone();
            let ids = (request.clone(), environment.clone());
            let preparing = blocking(move || {
                // Read each time, as the app does. If it does not load, nothing is sent.
                let says = load_settings(&personal).ok().map(|says| says.proxy);
                let proxy = PersonsProxy::new(says, system);
                prepared(&personal, &request, &environment, proxy, whole, &sources)
            });
            // What is ready late is dropped, and nothing of it is sent.
            let ready = tokio::time::timeout(self.limits.preparing, preparing).await;
            let ready = ready.map_err(|_| Refused::SlowToPrepare)???;
            // It can have been taken back while it was prepared: nothing has gone yet.
            if !self.is_allowed(&ids).await {
                return Err(Refused::NotAllowed);
            }
            // What is dropped is cut.
            let answered = tokio::select! {
                () = self.taken_back(&ids) => return Err(Refused::Stopped(Stopped::TakenBack)),
                answered = sending::send(ready, self.limits) => answered?,
            };
            if !self.is_allowed(&ids).await {
                return Err(Refused::Stopped(Stopped::TakenBack));
            }
            let status = answered.status;
            Ok((answered, CallEnd::Answered { status }))
        };
        let mut cancelled = std::pin::pin!(cancelled);
        self.turn(&mut cancelled).await?;
        let work = async {
            tokio::select! {
                biased;
                () = cancelled => Err(Refused::Cancelled),
                done = work => done,
            }
        };
        self.audited(asked, work).await
    }

    /// Whether the person lets agents use a request in an environment, as their file is now.
    async fn is_allowed(&self, (request, environment): &(String, String)) -> bool {
        let (personal, request, environment) =
            (self.personal.clone(), request.clone(), environment.clone());
        let look = move || {
            Access::load(&personal).is_ok_and(|access| access.allows(&request, &environment))
        };
        blocking(look).await.unwrap_or(false)
    }

    /// Ends when they do not any more.
    async fn taken_back(&self, ids: &(String, String)) {
        const EVERY: Duration = Duration::from_secs(1);
        while self.is_allowed(ids).await {
            tokio::time::sleep(EVERY).await;
        }
    }

    /// A call that asks for nothing that there is: `why` goes to the audit too, unless `cancelled`
    /// ends while it waits for its turn.
    pub async fn refuse(
        &self,
        asked: Asked,
        why: String,
        cancelled: impl Future<Output = ()>,
    ) -> Refusal {
        let work = async { Err::<((), CallEnd), _>(Refused::Arguments(why)) };
        if let Err(refusal) = self.turn(cancelled).await {
            return refusal;
        }
        match self.audited(asked, work).await {
            Ok(()) => self.refusal(Refused::Broken).await,
            Err(refusal) => refusal,
        }
    }

    /// `why`, as an agent is told it.
    async fn refusal(&self, why: Refused) -> Refusal {
        let said = match &why {
            Refused::Failed(error) => {
                let mut error = error.clone();
                error.problem.hide_the_way(HIDDEN);
                error.to_string()
            }
            Refused::NotSent(NotForAgent::NotSent(why)) => {
                Refused::NotSent(why.without_paths().into()).to_string()
            }
            other => other.to_string(),
        };
        let personal = self.personal.clone();
        let said = blocking(move || Places::of(&personal).out_of(&said)).await;
        let said = said.unwrap_or_else(|broken| broken.to_string());
        let why = Box::new(why);
        Refusal { why, said }
    }

    /// Waits until this call can be attended. One that is cancelled meanwhile did nothing, and is
    /// not in the audit: with no turn, nothing would stop how fast it grows.
    async fn turn(&self, cancelled: impl Future<Output = ()>) -> Result<(), Refusal> {
        let turn = tokio::select! {
            biased;
            () = cancelled => Err(Refused::Cancelled),
            turn = self.pace.turn(self.limits) => turn,
        };
        match turn {
            Ok(()) => Ok(()),
            Err(why) => Err(self.refusal(why).await),
        }
    }

    /// `work`, once it was its turn, told as an agent may be told it.
    async fn audited<T>(
        &self,
        asked: Asked,
        work: impl Future<Output = Result<(T, CallEnd), Refused>>,
    ) -> Result<T, Refusal> {
        match self.written_down(asked, work).await {
            Ok(result) => Ok(result),
            Err(why) => Err(self.refusal(why).await),
        }
    }

    /// Does `work` once the audit has what was asked, and gives its result once it has the end.
    async fn written_down<T>(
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
        told_once_kept(result, end, move |end| audit.end(id, end)).await
    }
}

/// `result`, once `keep` has written its `end`. When this program fails right then, what was sent
/// is told as sent.
async fn told_once_kept<T>(
    result: Result<T, Refused>,
    end: CallEnd,
    keep: impl FnOnce(&CallEnd) -> Result<(), AuditError> + Send + 'static,
) -> Result<T, Refused> {
    let may_have_sent = match &end {
        CallEnd::Answered { .. } | CallEnd::Failed { .. } => true,
        CallEnd::Listed | CallEnd::Refused { .. } => false,
    };
    match blocking(move || keep(&end)).await {
        Ok(Ok(())) => result,
        Ok(Err(error)) => Err(Refused::NotAudited(error)),
        Err(_) if may_have_sent => Err(Refused::NotTold),
        Err(broken) => Err(broken),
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

fn shown(text: &str) -> String {
    shortened(text, MOST_SHOWN)
}

/// The first `most` letters of `text`, in one line, without what is not seen or turns it around.
fn shortened(text: &str, most: usize) -> String {
    let ends_line = |c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}');
    let one_line = |letter: char| if ends_line(letter) { ' ' } else { letter };
    let mut letters = text.chars().map(one_line).filter(|c| !is_unseen(*c));
    let mut short: String = letters.by_ref().take(most).collect();
    if letters.next().is_some() {
        short.push('…');
    }
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn what_was_sent_is_told_when_writing_its_end_breaks() {
        let failed = CallEnd::Failed {
            detail: "no answer".to_owned(),
        };
        let refused = CallEnd::Refused {
            detail: "no".to_owned(),
        };
        for (end, was_sent) in [
            (CallEnd::Answered { status: 200 }, true),
            (failed, true),
            (CallEnd::Listed, false),
            (refused, false),
        ] {
            let kept = told_once_kept(Ok(1), end.clone(), |_| Ok(())).await;
            assert_eq!(kept.unwrap(), 1);
            let told = told_once_kept(Ok(1), end.clone(), |_| panic!("it breaks")).await;
            let is_told = match told.unwrap_err() {
                Refused::NotTold => true,
                Refused::Broken => false,
                other => panic!("{other:?}"),
            };
            assert_eq!(is_told, was_sent, "{end:?}");
        }
    }
}
