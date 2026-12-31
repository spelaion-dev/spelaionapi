//! Sending a request (ADR-003): once, by a connection of ours, each part with its time, its limit
//! and its error. Nothing here sends anything again on its own.
//!
//! It takes a request with nothing left to replace: variables, credentials and trust are decided
//! before. An answer that points somewhere else is followed only as `redirects` says: that is
//! another request, which goes once too.

mod auth_secret;
mod by_proxy;
mod connect;
mod content;
mod cookies;
mod draft;
mod error;
mod greeting;
mod idle;
mod kept_cookies;
mod lifecycle;
mod outgoing;
mod payload;
mod pulse;
mod receive;
mod redirects;
mod route;
mod route_error;
mod route_questions;
mod sent_secrets;
mod signing;
#[cfg(test)]
mod tests;
mod tls;
mod tls_certificate;
mod way;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hyper::body::Incoming;
use hyper::client::conn::TrySendError;
use hyper::header::{COOKIE, HOST, HeaderValue, SET_COOKIE};
use hyper::{Request, Response, Uri};
use spelaion_files::keychain::Keychain;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::body::Body;
use crate::collections::OnlyHttp;
use crate::proxy::ProxyTerms;
use by_proxy::say_who;
use connect::{Connection, Sender, has_too_many, open};
use cookies::Cookies;
use error::chain;
use idle::{Idle, Key, time_kept};
use lifecycle::{Lifecycle, Stream};
use payload::{Sent, Upload};
use receive::{drop_body, follow, head_of, receive};
use redirects::{Next, after, tls_elsewhere};
use route::Routes;
use route_questions::Waiting;
use signing::{BodyHash, Signed};
use tls::TlsConfigs;

pub(crate) use auth_secret::secrets_of;
pub(crate) use content::{For, boundary, files_of, sent_parts, written_form};
pub use cookies::{CookieProblem, CookieShown, CookieWritten};
pub use draft::{Draft, DraftProblem, HeaderFrom};
pub(crate) use draft::{Made, Parts, Uses, Whole, address_with, up_to_path};
pub use error::{Arrival, Limit, SendError, SendProblem, TlsProblem, Unreached};
pub use kept_cookies::{Kept, KeptProblem};
pub use lifecycle::{ConnectPhase, Failure, Phase, SendState, Timings};
pub use outgoing::{Outgoing, OutgoingProblem};
pub(crate) use outgoing::{read_header, read_method};
pub(crate) use payload::BodyShown;
pub use payload::Payload;
pub use receive::{Answer, Cut, Head, HttpVersion};
pub use redirects::{Following, Hop, NotFollowed, Redirects, USUAL_REDIRECTS};
pub use route::Route;
pub(crate) use route::{ProxyPart, RouteParts};
pub use route_error::{RouteError, RouteProblem, RouteStep};
pub use route_questions::{Asked, RouteAnswer, RouteQuestion, Said};
pub use rustls::pki_types::{CertificateDer, PrivateKeyDer};
pub(crate) use sent_secrets::SentSecrets;
pub use signing::AwsField;
pub use tls::{ClientIdentity, IdentityProblem, TlsSettings};
pub use way::Way;

/// How a request is sent: what its environment and its own options decide.
#[derive(Debug, Clone, Default)]
pub struct Terms {
    /// The environment it is sent in, by its key. A connection opened in one is never used in
    /// another, nor is a cookie.
    pub environment: Option<String>,
    /// The network profile that its environment names: the way to its servers, the ones that an
    /// answer points to included.
    pub route: Option<Route>,
    /// What says the way to each server when there is no profile. `None`: directly.
    pub proxy: Option<ProxyTerms>,
    pub tls: TlsSettings,
    pub limits: Limits,
    pub redirects: Redirects,
    /// The only version of HTTP that is spoken. `None`: the one that is agreed with each server,
    /// and in the clear HTTP/1.1.
    pub http: Option<OnlyHttp>,
    pub cookies: CookieUse,
}

/// What a send does with the cookies of its environment. A `Cookie` that the person writes goes
/// always.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CookieUse {
    pub go: bool,
    /// Whether the ones that an answer sets are kept.
    pub are_taken: bool,
}

impl Default for CookieUse {
    fn default() -> Self {
        Self {
            go: true,
            are_taken: true,
        }
    }
}

/// How long a send may take, without what the person takes to answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// To open the connection, TLS included.
    pub connect: Duration,
    /// The whole send. `None`: as long as it takes, and the person can cancel it. An answer that is
    /// a stream has to start within it, and then takes as long as it takes.
    pub whole: Option<Duration>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(30),
            whole: None,
        }
    }
}

/// Sends requests, and keeps connections open between them, and the cookies that the servers
/// set. Clones share both.
#[derive(Clone, Default)]
pub struct Client {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    idle: Arc<Idle>,
    routes: Arc<Routes>,
    tls: Arc<TlsConfigs>,
    cookies: Arc<Cookies>,
    /// The bytes that a body can have, once it is decoded.
    most: Option<u64>,
}

impl Shared {
    /// The `Cookie` that goes with `outgoing`. Whoever writes one says all that goes in it.
    fn cookie_for(&self, environment: &Option<String>, outgoing: &Outgoing) -> Option<String> {
        let own = outgoing.headers.contains_key(COOKIE);
        let now = SystemTime::now();
        (!own)
            .then(|| self.cookies.header_for(environment, outgoing, now))
            .flatten()
    }

    /// Once the ones that were kept are read, which can wait for the keychain for as long as it
    /// takes: `within` holds here too.
    async fn cookies_opened(
        &self,
        environment: &Option<String>,
        within: Option<Deadline>,
        lifecycle: &Lifecycle,
    ) -> Result<(), SendError> {
        if self.cookies.is_to_be_opened(environment) {
            let (cookies, environment) = (self.cookies.clone(), environment.clone());
            let opening = move || cookies.open(&environment, SystemTime::now());
            // With no thread for it they are not read, and it is sent without them.
            let opening = tokio::task::spawn_blocking(opening);
            if let Err(Passed(deadline)) = Deadline::hold(within, lifecycle, opening).await {
                let after = deadline.after;
                let problem = SendProblem::KeychainSilent { after };
                return Err(SendError::new(lifecycle.phase(), problem).unsent());
            }
        }
        Ok(())
    }

    /// Nobody waits for it: the send goes on.
    fn save_cookies(&self, environment: &Option<String>) {
        let (cookies, environment) = (self.cookies.clone(), environment.clone());
        tokio::task::spawn_blocking(move || cookies.save(&environment, SystemTime::now()));
    }
}

/// A send under way. Dropping it cancels it.
#[derive(Debug)]
pub struct Sending {
    states: watch::Receiver<SendState>,
    /// The send ends when this is dropped.
    cancel: Option<oneshot::Sender<()>>,
    unverified: bool,
    secrets: SentSecrets,
    waiting: Arc<Waiting>,
}

/// When this program was built, as `build.rs` says it.
fn built() -> SystemTime {
    let since = env!("SPELAIONAPI_BUILT").parse().unwrap_or_default();
    UNIX_EPOCH + Duration::from_secs(since)
}

impl Client {
    pub fn new() -> Self {
        Self::default()
    }

    /// One that keeps no body of more than `most` bytes, once it is decoded: the send fails.
    pub fn keeping_at_most(most: u64) -> Self {
        let shared = Shared {
            most: Some(most),
            ..Shared::default()
        };
        Self {
            shared: Arc::new(shared),
        }
    }

    /// One that keeps in the folder of the person the cookies of the environments that they choose,
    /// with their keys in `keychain` (ADR-018). Only the app is one: no other reads what was kept.
    pub fn keeping_cookies(personal: &Path, keychain: Arc<dyn Keychain>) -> Self {
        let folder = personal.join("api/cookies");
        let shared = Shared {
            cookies: Arc::new(Cookies::kept_in(folder, keychain, built())),
            ..Shared::default()
        };
        Self {
            shared: Arc::new(shared),
        }
    }

    /// Sends `outgoing`, once. It needs a tokio runtime.
    pub fn send(&self, outgoing: Outgoing, terms: Terms) -> Sending {
        let (lifecycle, states) = Lifecycle::new();
        let (cancel, cancelled) = oneshot::channel::<()>();
        let waiting = lifecycle.waiting();
        let unverified = terms.is_unverified(&outgoing);
        let shared = self.shared.clone();
        let secrets = SentSecrets::default();
        let noted = secrets.clone();
        tokio::spawn(async move {
            let lifecycle = Arc::new(lifecycle);
            tokio::select! {
                biased;
                _ = cancelled => lifecycle.cancelled(),
                () = run(&shared, outgoing, terms, &noted, &lifecycle) => {}
            }
        });
        let cancel = Some(cancel);
        Sending {
            states,
            cancel,
            unverified,
            secrets,
            waiting,
        }
    }

    /// The cookies of an environment, by its key; with `None`, the ones of what is sent in none.
    /// Where they are kept, this and all that has to do with them can wait for the keychain: it must
    /// not be on an async runtime's thread.
    pub fn cookies(&self, environment: Option<String>) -> Vec<CookieShown> {
        self.open_cookies(&environment);
        self.shared.cookies.shown(&environment, SystemTime::now())
    }

    /// Reads the ones that were kept, for what is sent next not to wait for them.
    pub fn open_cookies(&self, environment: &Option<String>) {
        self.shared.cookies.open(environment, SystemTime::now());
    }

    /// Whether they are kept after closing the app, and what is wrong with it.
    pub fn cookies_kept(&self, environment: &Option<String>) -> Kept {
        self.open_cookies(environment);
        self.shared.cookies.kept(environment)
    }

    /// Only once a guarded environment was asked about: `OpenEnvironment::keep_cookies`.
    pub(crate) fn keep_cookies(&self, environment: String) -> Result<(), KeptProblem> {
        self.shared.cookies.keep(environment, SystemTime::now())
    }

    /// Deletes the file of an environment and its key. Its cookies go on until the app closes.
    pub fn keep_cookies_no_more(&self, environment: &str) -> Result<(), KeptProblem> {
        self.shared.cookies.keep_no_more(environment)
    }

    /// Leaves the cookies that are kept to the program that starts now, in place of this one, which
    /// writes none after. It takes some seconds at most: a keychain that asks the person does not
    /// stop the app from starting again.
    pub fn let_go_of_cookies(&self) {
        const MOST: Duration = Duration::from_secs(5);
        self.shared.cookies.let_go(MOST);
    }

    /// Takes out of every file the cookies that nobody used for too long, also of the environments
    /// that are not opened again.
    pub fn forget_old_cookies(&self) {
        self.shared.cookies.forget_old(SystemTime::now());
    }

    /// What one of them is worth. `None` when it is not there any more.
    pub fn cookie_value(&self, environment: Option<String>, id: u32) -> Option<String> {
        self.shared.cookies.value(&environment, id)
    }

    /// Keeps one that the person wrote, or changes the one that has that number.
    pub fn write_cookie(
        &self,
        environment: Option<String>,
        id: Option<u32>,
        cookie: CookieWritten,
    ) -> Result<(), CookieProblem> {
        let now = SystemTime::now();
        self.open_cookies(&environment);
        self.shared.cookies.write(&environment, id, cookie, now)?;
        self.shared.cookies.save(&environment, now);
        Ok(())
    }

    pub fn delete_cookie(&self, environment: Option<String>, id: u32) {
        self.shared.cookies.delete(&environment, id);
        self.shared.cookies.save(&environment, SystemTime::now());
    }

    /// The names of the cookies that would go with `outgoing` in an environment, in order.
    pub(crate) fn cookies_for(
        &self,
        environment: &Option<String>,
        outgoing: &Outgoing,
    ) -> Vec<String> {
        let cookie = self.shared.cookie_for(environment, outgoing);
        let pairs = cookie.iter().flat_map(|cookie| cookie.split("; "));
        let name = |pair: &str| pair.split('=').next().unwrap_or_default().to_owned();
        pairs.map(name).collect()
    }

    /// Deletes the ones of that environment, and no other's.
    pub fn clear_cookies(&self, environment: Option<String>) {
        self.open_cookies(&environment);
        self.shared.cookies.clear(&environment);
        self.shared.cookies.save(&environment, SystemTime::now());
    }
}

impl Terms {
    /// Whether `outgoing` goes by TLS to a server that is not verified: anybody on the way could
    /// be it. In clear there is nothing to verify, and its address says so.
    pub(crate) fn is_unverified(&self, outgoing: &Outgoing) -> bool {
        self.tls.unverified && outgoing.server.secure
    }
}

impl Sending {
    /// The secrets that only the send knows, for the history: it has them as they are sent.
    pub(crate) fn secrets(&self) -> SentSecrets {
        self.secrets.clone()
    }

    /// Whether its server is not verified. Whoever shows the send shows this too.
    pub fn is_unverified(&self) -> bool {
        self.unverified
    }

    pub fn state(&self) -> SendState {
        self.states.borrow().clone()
    }

    /// Its states as they change. Whoever is slow sees the last one, not every one.
    pub fn states(&self) -> watch::Receiver<SendState> {
        self.states.clone()
    }

    /// Answers what it asks, by the number of the question. `false`: it does not ask that, or not
    /// any more.
    pub fn answer(&self, question: u32, answer: RouteAnswer) -> bool {
        self.waiting.answer(question, answer)
    }

    /// Stops it. Its state says when it has, and it may have ended just before.
    pub fn cancel(&mut self) {
        self.cancel = None;
    }

    /// Waits for its end.
    pub async fn ended(&mut self) -> SendState {
        // An error says that the send has let go of its state, which is final before that
        // (`Lifecycle`).
        let _ = self.states.wait_for(SendState::is_final).await;
        self.state()
    }
}

/// A time limit under way.
#[derive(Debug, Clone, Copy)]
struct Deadline {
    limit: Limit,
    after: Duration,
    at: Instant,
    /// How long the person had taken to answer when it was set, which is not of its time.
    answering: Duration,
}

/// A time limit that passed.
struct Passed(Deadline);

impl Deadline {
    /// `None` when it is further than time can be counted.
    fn new(limit: Limit, after: Duration, lifecycle: &Lifecycle) -> Option<Self> {
        let at = Instant::now().checked_add(after)?;
        Some(Self {
            limit,
            after,
            at,
            answering: lifecycle.answering(),
        })
    }

    /// When it passes if nothing more is asked. `None`: further than time can be counted.
    fn due(&self, lifecycle: &Lifecycle) -> Option<Instant> {
        let took = lifecycle.answering().saturating_sub(self.answering);
        self.at.checked_add(took)
    }

    async fn hold<T>(
        deadline: Option<Self>,
        lifecycle: &Lifecycle,
        work: impl Future<Output = T>,
    ) -> Result<T, Passed> {
        let Some(deadline) = deadline else {
            return Ok(work.await);
        };
        tokio::select! {
            biased;
            done = work => Ok(done),
            () = lifecycle.passes(deadline.at, deadline.answering) => Err(Passed(deadline)),
        }
    }
}

impl Passed {
    fn error(&self, phase: Phase) -> SendError {
        let Self(Deadline { limit, after, .. }) = *self;
        SendError::new(phase, SendProblem::TimedOut { limit, after })
    }
}

async fn run(
    shared: &Shared,
    outgoing: Outgoing,
    terms: Terms,
    secrets: &SentSecrets,
    lifecycle: &Arc<Lifecycle>,
) {
    let whole = terms
        .limits
        .whole
        .and_then(|after| Deadline::new(Limit::Whole, after, lifecycle));
    match exchange(shared, outgoing, terms, whole, secrets, lifecycle).await {
        Ok(Ended::Whole {
            head,
            body,
            received,
            not_followed,
        }) => lifecycle.done(|timings, hops| {
            Answer::new(head, body, received, timings).after(hops, not_followed)
        }),
        Ok(Ended::Stream) => {
            lifecycle.stream_ended(None);
        }
        Err(error) => lifecycle.failed(error),
    }
}

/// The last answer of a send.
enum Ended {
    Whole {
        head: Arc<Head>,
        body: Body,
        received: u64,
        not_followed: Option<NotFollowed>,
    },
    /// The lifecycle has it, as it came.
    Stream,
}

/// Sends `outgoing`, and then what each answer points to, if it is followed.
async fn exchange(
    shared: &Shared,
    mut outgoing: Outgoing,
    mut terms: Terms,
    whole: Option<Deadline>,
    secrets: &SentSecrets,
    lifecycle: &Arc<Lifecycle>,
) -> Result<Ended, SendError> {
    let mut followed = 0;
    loop {
        let Answered {
            key,
            response,
            sent,
            connection,
        } = answer_to(shared, &outgoing, &terms, whole, secrets, lifecycle).await?;
        let headers = response.headers();
        if terms.cookies.are_taken {
            let is_to_be_saved = shared.cookies.take(
                &terms.environment,
                &outgoing,
                headers
                    .get_all(SET_COOKIE)
                    .iter()
                    .map(HeaderValue::as_bytes),
                SystemTime::now(),
            );
            if is_to_be_saved {
                shared.save_cookies(&terms.environment);
            }
        }
        let time = time_kept(headers);
        let status = response.status().as_u16();
        let has_gone = sent.at().is_some();
        let not_followed = match after(
            &terms.redirects,
            &outgoing,
            status,
            headers,
            has_gone,
            followed,
            secrets,
        ) {
            Next::End(why) => why,
            Next::Ask(asked) => {
                lifecycle.followed(|timings| Hop {
                    status: asked.status,
                    timings,
                    method: asked.outgoing.method().to_owned(),
                    address: asked.outgoing.address(),
                    elsewhere: asked.elsewhere,
                });
                if drop_body(response.into_body()).await && has_gone {
                    shared.idle.keep(key, connection, time).await;
                }
                if asked.elsewhere {
                    terms.tls = tls_elsewhere(&terms.tls);
                }
                outgoing = asked.outgoing;
                followed += 1;
                continue;
            }
        };
        let head = Arc::new(head_of(&response));
        // The server had started to answer, and the rest of the body could not be read.
        let unread = |error: SendError| match sent.problem() {
            Some(problem) => SendError { problem, ..error },
            None => error,
        };
        let ended = if let Some(events) = head.events() {
            lifecycle.streams(Stream {
                head: head.clone(),
                events: events.clone(),
                not_followed,
                received: 0,
            });
            let followed =
                follow(response.into_body(), &head, &events, lifecycle, shared.most).await;
            followed.map_err(unread)?;
            Ended::Stream
        } else {
            lifecycle.answered(head.clone());
            let received =
                receive(response.into_body(), &head, lifecycle, whole, shared.most).await;
            let (body, received) = received.map_err(unread)?;
            Ended::Whole {
                head,
                body,
                received,
                not_followed,
            }
        };
        shared.idle.keep(key, connection, time).await;
        return Ok(ended);
    }
}

/// The start of an answer, and the connection that it comes by.
struct Answered {
    key: Key,
    response: Response<Incoming>,
    sent: Sent,
    connection: Connection,
}

/// Sends one request, once, and waits for the start of its answer.
async fn answer_to(
    shared: &Shared,
    outgoing: &Outgoing,
    terms: &Terms,
    whole: Option<Deadline>,
    secrets: &SentSecrets,
    lifecycle: &Arc<Lifecycle>,
) -> Result<Answered, SendError> {
    let body = hash_to_sign(outgoing, whole, lifecycle).await?;
    let limit = terms.limits.connect;
    let within = to_connect(limit, whole, lifecycle);
    let route = way::find(terms, outgoing, within, lifecycle).await?;
    let key = Key::of(outgoing, terms, route);
    // One that has nothing to do with them does not wait for the keychain.
    if terms.cookies.go || terms.cookies.are_taken {
        shared
            .cookies_opened(&key.environment, within, lifecycle)
            .await?;
    }
    let cookie = (terms.cookies.go)
        .then(|| shared.cookie_for(&key.environment, outgoing))
        .flatten();
    if let Some(cookie) = &cookie {
        secrets.note_cookies(cookie);
        let now = SystemTime::now();
        if (shared.cookies).use_for(&key.environment, outgoing, now) {
            shared.save_cookies(&key.environment);
        }
    }
    let mut kept = shared.idle.take(&key, secrets);
    loop {
        let used_again = kept.is_some();
        let mut connection = match kept.take() {
            Some(connection) => connection,
            None => connect(shared, &key, within, secrets, lifecycle).await?,
        };
        // Now, and not before the way was open: a server takes it for some minutes alone, and the
        // person may have been asked something.
        let signed = sign(outgoing, body, secrets)?;
        lifecycle.sending();
        let more = More {
            signed: signed.as_ref(),
            cookie: cookie.as_deref(),
        };
        match ask(&mut connection, outgoing, more, whole, lifecycle).await {
            Ok((response, sent)) => {
                let routes = &shared.routes;
                let answered = routes.answered(&connection, outgoing, response.status());
                Deadline::hold(whole, lifecycle, answered)
                    .await
                    .map_err(|passed| passed.error(lifecycle.phase()))??;
                return Ok(Answered {
                    key,
                    response,
                    sent,
                    connection,
                });
            }
            // The only way round this loop, and only once: a connection that was open had
            // closed, and hyper gave the request back with not a byte of it written. What goes
            // by the new one is the first send.
            Err(NotAnswered::GivenBack(_)) if used_again => {}
            Err(NotAnswered::GivenBack(error)) => return Err(error.unsent()),
            Err(NotAnswered::Failed(error)) => return Err(error),
        }
    }
}

/// The hash of a body that is to be signed, read before anything is connected. `None`: nothing
/// signs it.
async fn hash_to_sign(
    outgoing: &Outgoing,
    whole: Option<Deadline>,
    lifecycle: &Lifecycle,
) -> Result<Option<BodyHash>, SendError> {
    if outgoing.signs.is_none() {
        return Ok(None);
    }
    let hash = Deadline::hold(whole, lifecycle, outgoing.body.hash()).await;
    let unread = |problem| SendError::new(Phase::Upload, problem);
    hash.map_err(|passed| passed.error(Phase::Upload))
        .and_then(|hash| hash.map(Some).map_err(unread))
        .map_err(SendError::unsent)
}

/// What `outgoing` is signed with, if it is, whose body has that hash. It is noted before anybody
/// is told it.
fn sign(
    outgoing: &Outgoing,
    body: Option<BodyHash>,
    secrets: &SentSecrets,
) -> Result<Option<Signed>, SendError> {
    let (Some(keys), Some(body)) = (&outgoing.signs, body) else {
        return Ok(None);
    };
    let internal = |_| SendError::new(Phase::Upload, SendProblem::Internal).unsent();
    let signed = keys.sign(outgoing, body, SystemTime::now());
    let signed = signed.map_err(internal)?;
    secrets.note_whole(&signed.signature);
    // It is a number in hexadecimal: in capitals it is the same one.
    secrets.note_whole(&signed.signature.to_uppercase());
    Ok(Some(signed))
}

/// What a request is sent with, besides what it has.
#[derive(Clone, Copy)]
struct More<'a> {
    signed: Option<&'a Signed>,
    cookie: Option<&'a str>,
}

/// A task that ends when nobody waits for it.
struct Task<T>(JoinHandle<T>);

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// When a connection has to be open: the first of the two limits that passes.
fn to_connect(limit: Duration, whole: Option<Deadline>, lifecycle: &Lifecycle) -> Option<Deadline> {
    [Deadline::new(Limit::Connect, limit, lifecycle), whole]
        .into_iter()
        .flatten()
        .min_by_key(|deadline| {
            let due = deadline.due(lifecycle);
            (due.is_none(), due)
        })
}

/// Opens a connection in a task of its own: verifying a certificate can block its thread for
/// seconds on Windows, and neither a limit nor a cancel waits for that (ADR-003).
async fn connect(
    shared: &Shared,
    key: &Key,
    within: Option<Deadline>,
    secrets: &SentSecrets,
    lifecycle: &Arc<Lifecycle>,
) -> Result<Connection, SendError> {
    let started = std::time::Instant::now();
    let mut task = Task(tokio::spawn(open(
        key.clone(),
        shared.routes.clone(),
        shared.tls.clone(),
        secrets.clone(),
        lifecycle.clone(),
    )));
    match Deadline::hold(within, lifecycle, &mut task.0).await {
        Ok(Ok(opened)) => opened,
        // It panicked.
        Ok(Err(_)) => Err(SendError::new(lifecycle.phase(), SendProblem::Internal)),
        Err(passed) => {
            let phase = lifecycle.phase();
            // Nothing came back by the way: it may be of a network that is not there any more.
            if phase == Phase::Tcp
                && let Some(route) = &key.route
            {
                shared.routes.silent(&key.environment, route, started);
            }
            Err(passed.error(phase))
        }
    }
}

/// Why there is no answer.
enum NotAnswered {
    /// hyper gave the request back: not a byte of it was written.
    GivenBack(SendError),
    Failed(SendError),
}

/// Sends the request by `connection`, and waits for the start of its answer.
async fn ask(
    connection: &mut Connection,
    outgoing: &Outgoing,
    more: More<'_>,
    whole: Option<Deadline>,
    lifecycle: &Lifecycle,
) -> Result<(Response<Incoming>, Sent), NotAnswered> {
    let body = more.signed.map(|signed| signed.body);
    let (upload, sent) = Upload::new(outgoing.body.clone(), body);
    let internal = |_| {
        let error = SendError::new(Phase::Upload, SendProblem::Internal);
        NotAnswered::Failed(error.unsent())
    };
    let request = write(outgoing, more, connection, upload).map_err(internal)?;
    let answered = match &mut connection.sender {
        Sender::Http1(sender) => {
            Deadline::hold(whole, lifecycle, sender.try_send_request(request)).await
        }
        Sender::Http2(sender, pulse) => {
            pulse.asks();
            Deadline::hold(whole, lifecycle, sender.try_send_request(request)).await
        }
    };
    let phase = match sent.at() {
        Some(at) => {
            lifecycle.sent(at);
            Phase::Wait
        }
        None => Phase::Upload,
    };
    match answered {
        Ok(Ok(response)) if has_too_many(response.headers()) => {
            Err(NotAnswered::Failed(too_many_headers(phase)))
        }
        Ok(Ok(response)) => Ok((response, sent)),
        Ok(Err(_)) if let Some(problem) = sent.problem() => {
            Err(NotAnswered::Failed(SendError::new(phase, problem)))
        }
        Ok(Err(error)) => Err(not_answered(error, phase, connection, outgoing)),
        Err(passed) => Err(NotAnswered::Failed(passed.error(phase))),
    }
}

/// The request as each version wants it: HTTP/1.1 has the path and a `Host`, first; HTTP/2 takes
/// both from the whole address. A proxy is asked for the whole address, by who goes by it.
fn write(
    outgoing: &Outgoing,
    More { signed, cookie }: More<'_>,
    connection: &Connection,
    upload: Upload,
) -> Result<Request<Upload>, hyper::http::Error> {
    let request = Request::builder().method(outgoing.method.clone());
    let mut request = match &connection.sender {
        Sender::Http1(_) => request
            .uri(if connection.forwards {
                outgoing.whole_for_proxy()?
            } else {
                Uri::from(outgoing.target.clone())
            })
            .header(HOST, HeaderValue::from_str(outgoing.authority.as_str())?),
        Sender::Http2(..) => request.uri(outgoing.whole()?),
    };
    if let Some(headers) = request.headers_mut() {
        for (name, value) in &outgoing.headers {
            headers.append(name, value.clone());
        }
        for (name, value) in signed.iter().flat_map(|signed| &signed.headers) {
            headers.insert(name, value.clone());
        }
        if let Some(cookie) = cookie {
            let mut cookie = HeaderValue::from_bytes(cookie.as_bytes())?;
            // By HTTP/2 it is not kept in what both sides remember of the headers.
            cookie.set_sensitive(true);
            headers.insert(COOKIE, cookie);
        }
        say_who(headers, connection);
    }
    request.body(upload)
}

fn too_many_headers(phase: Phase) -> SendError {
    SendError::new(phase, SendProblem::HeadersTooLarge).answered()
}

fn not_answered(
    mut error: TrySendError<Request<Upload>>,
    phase: Phase,
    connection: &Connection,
    outgoing: &Outgoing,
) -> NotAnswered {
    let given_back = error.take_message().is_some();
    let error = error.error();
    let detail = chain(error);
    // The handshake was over for us and not for the server: it never read the request.
    if let Some(reason) = connection.refusal.why() {
        let problem = SendProblem::Tls {
            host: outgoing.server.name(),
            reason,
            detail,
        };
        return NotAnswered::Failed(SendError::new(Phase::Tls, problem));
    }
    if error.is_parse_too_large() {
        return NotAnswered::Failed(too_many_headers(phase));
    }
    let problem = if error.is_parse() {
        SendProblem::NotHttp { detail }
    } else {
        SendProblem::Lost { detail }
    };
    let error = SendError::new(phase, problem);
    if given_back {
        NotAnswered::GivenBack(error)
    } else {
        NotAnswered::Failed(error)
    }
}
