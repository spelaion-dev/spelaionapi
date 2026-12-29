//! Sending a request (ADR-003): once, by a connection of ours, each part with its time, its limit
//! and its error. Nothing here sends anything again on its own.
//!
//! It takes a request with nothing left to replace: variables, credentials and trust are decided
//! before. An answer that points somewhere else is followed only as `redirects` says: that is
//! another request, which goes once too.

mod auth_secret;
mod connect;
mod content;
mod cookies;
mod draft;
mod error;
mod idle;
mod lifecycle;
mod outgoing;
mod overheard;
mod payload;
mod pulse;
mod receive;
mod redirects;
mod route;
mod route_error;
mod route_questions;
#[cfg(test)]
mod tests;
mod tls;
mod tls_certificate;
mod tls_shown;

use std::fmt;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use hyper::body::Incoming;
use hyper::client::conn::TrySendError;
use hyper::header::{COOKIE, HOST, HeaderValue, SET_COOKIE};
use hyper::{Request, Response, Uri};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::body::Body;
use crate::conversation::Conversation;
use crate::known_secrets::KnownSecrets;
use connect::{Connection, Sender, has_too_many, open};
use cookies::Cookies;
use error::chain;
use idle::{Idle, Key};
use lifecycle::{Lifecycle, Stream};
use overheard::{Listening, by_http2};
use payload::{Sent, Upload};
use receive::{drop_body, follow, head_of, receive};
use redirects::{Next, after, tls_elsewhere};
use route::Routes;
use route_questions::Waiting;
use tls::TlsConfigs;

pub(crate) use auth_secret::secrets_of;
pub(crate) use content::{boundary, files_of, sent_parts, written_form};
pub use cookies::CookieShown;
pub(crate) use cookies::SentCookies;
pub use draft::{Draft, DraftProblem};
pub(crate) use draft::{Made, Uses, as_it_reads};
pub use error::{Arrival, Limit, SendError, SendProblem, TlsProblem, Unreached};
pub use lifecycle::{ConnectPhase, Failure, Phase, SendState, Timings};
pub use outgoing::{Outgoing, OutgoingProblem};
pub(crate) use outgoing::{read_header, read_method};
pub(crate) use overheard::{Agreed, Exchange, Line, Lines, Overheard, Reached, SentBody};
pub use payload::Payload;
pub use receive::{Answer, Cut, Head, HttpVersion};
pub use redirects::{Following, Hop, NotFollowed, Redirects};
pub use route::Route;
pub(crate) use route::RouteParts;
pub use route_error::{RouteError, RouteProblem, RouteStep};
pub use route_questions::{Asked, RouteAnswer, RouteQuestion};
pub use rustls::pki_types::{CertificateDer, PrivateKeyDer};
pub use tls::{ClientIdentity, IdentityProblem, TlsSettings};
pub(crate) use tls_shown::says;

/// How a request is sent: what its environment and its own options decide.
#[derive(Debug, Clone, Default)]
pub struct Terms {
    /// The environment it is sent in, by its key. A connection opened in one is never used in
    /// another, nor is a cookie.
    pub environment: Option<String>,
    /// The way to its servers, the ones that an answer points to included. `None`: directly.
    pub route: Option<Route>,
    pub tls: TlsSettings,
    pub limits: Limits,
    pub redirects: Redirects,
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
    cookies: Cookies,
}

/// A send under way. Dropping it cancels it.
pub struct Sending {
    states: watch::Receiver<SendState>,
    /// The send ends when this is dropped.
    cancel: Option<oneshot::Sender<()>>,
    unverified: bool,
    waiting: Arc<Waiting>,
    telling: Telling,
}

/// What went and came by the network in a send, and the secrets that it had, to tell the first
/// without the second. It has no `Debug`.
#[derive(Clone)]
pub struct Telling(Arc<Told>);

struct Told {
    overheard: Overheard,
    known: KnownSecrets,
    cookies: SentCookies,
    made: OnceLock<Arc<Conversation>>,
}

impl Telling {
    fn new(overheard: Overheard, known: KnownSecrets, cookies: SentCookies) -> Self {
        let made = OnceLock::new();
        Self(Arc::new(Told {
            overheard,
            known,
            cookies,
            made,
        }))
    }

    /// Made the first time, which can take a while: call it where blocking is allowed.
    pub fn conversation(&self) -> Arc<Conversation> {
        let Told {
            overheard,
            known,
            cookies,
            made,
        } = &*self.0;
        let make = || Arc::new(Conversation::of(overheard, known, cookies));
        made.get_or_init(make).clone()
    }
}

/// What it was sent with, and what came, can be secret.
impl fmt::Debug for Sending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sending")
            .field("states", &self.states)
            .field("unverified", &self.unverified)
            .finish_non_exhaustive()
    }
}

impl Client {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sends `outgoing`, once. It needs a tokio runtime.
    pub fn send(&self, outgoing: Outgoing, terms: Terms) -> Sending {
        let (lifecycle, states) = Lifecycle::new();
        let (cancel, cancelled) = oneshot::channel::<()>();
        let waiting = lifecycle.waiting();
        let unverified = terms.is_unverified(&outgoing);
        let shared = self.shared.clone();
        let cookies = SentCookies::default();
        let noted = cookies.clone();
        let overheard = Overheard::default();
        let hears = overheard.clone();
        tokio::spawn(async move {
            let lifecycle = Arc::new(lifecycle);
            tokio::select! {
                biased;
                _ = cancelled => lifecycle.cancelled(),
                () = run(&shared, outgoing, terms, &noted, &hears, &lifecycle) => {}
            }
        });
        let cancel = Some(cancel);
        Sending {
            states,
            cancel,
            unverified,
            waiting,
            telling: Telling::new(overheard, KnownSecrets::default(), cookies),
        }
    }

    /// The cookies of an environment, by its key; with `None`, the ones of what is sent in none.
    pub fn cookies(&self, environment: Option<String>) -> Vec<CookieShown> {
        self.shared.cookies.shown(&environment, SystemTime::now())
    }

    /// What one of them is worth. `None` when it is not there any more.
    pub fn cookie_value(&self, environment: Option<String>, id: u32) -> Option<String> {
        self.shared.cookies.value(&environment, id)
    }

    pub fn delete_cookie(&self, environment: Option<String>, id: u32) {
        self.shared.cookies.delete(&environment, id);
    }

    /// Deletes the ones of that environment, and no other's.
    pub fn clear_cookies(&self, environment: Option<String>) {
        self.shared.cookies.clear(&environment);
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
    /// The cookies that go with it, for the history: it has them as they are sent.
    pub(crate) fn cookies(&self) -> SentCookies {
        self.telling.0.cookies.clone()
    }

    /// The same send, whose secrets are `known`: they are taken out of what is told of it.
    pub(crate) fn knowing(self, known: KnownSecrets) -> Self {
        let Told {
            overheard, cookies, ..
        } = &*self.telling.0;
        Self {
            telling: Telling::new(overheard.clone(), known, cookies.clone()),
            ..self
        }
    }

    /// What was said in it, once it has ended.
    pub fn telling(&self) -> Option<Telling> {
        let is_over = self.states.borrow().is_final();
        is_over.then(|| self.telling.clone())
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
    cookies: &SentCookies,
    overheard: &Overheard,
    lifecycle: &Arc<Lifecycle>,
) {
    let whole = terms
        .limits
        .whole
        .and_then(|after| Deadline::new(Limit::Whole, after, lifecycle));
    match exchange(
        shared, outgoing, terms, whole, cookies, overheard, lifecycle,
    )
    .await
    {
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
    cookies: &SentCookies,
    overheard: &Overheard,
    lifecycle: &Arc<Lifecycle>,
) -> Result<Ended, SendError> {
    let mut followed = 0;
    loop {
        let listening = overheard.next(outgoing.to());
        let Answered {
            key,
            response,
            sent,
            connection,
        } = answer_to(
            shared, &outgoing, &terms, whole, cookies, &listening, lifecycle,
        )
        .await?;
        let headers = response.headers();
        shared.cookies.take(
            &terms.environment,
            &outgoing,
            headers
                .get_all(SET_COOKIE)
                .iter()
                .map(HeaderValue::as_bytes),
            SystemTime::now(),
        );
        let status = response.status().as_u16();
        let has_gone = sent.at().is_some();
        let not_followed = match after(
            &terms.redirects,
            &outgoing,
            status,
            headers,
            has_gone,
            followed,
            cookies,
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
                    shared.idle.keep(key, connection).await;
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
            let followed = follow(response.into_body(), &head, &events, lifecycle).await;
            followed.map_err(unread)?;
            Ended::Stream
        } else {
            lifecycle.answered(head.clone());
            let received = receive(response.into_body(), &head, lifecycle, whole).await;
            let (body, received) = received.map_err(unread)?;
            Ended::Whole {
                head,
                body,
                received,
                not_followed,
            }
        };
        shared.idle.keep(key, connection).await;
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
    cookies: &SentCookies,
    listening: &Listening,
    lifecycle: &Arc<Lifecycle>,
) -> Result<Answered, SendError> {
    let key = Key {
        environment: terms.environment.clone(),
        route: terms.route.clone(),
        server: outgoing.server.clone(),
        tls: terms.tls.clone(),
    };
    // Whoever writes a `Cookie` says all that goes in it.
    let own = outgoing.headers.contains_key(COOKIE);
    let now = SystemTime::now();
    let cookie = (!own)
        .then(|| shared.cookies.header_for(&key.environment, outgoing, now))
        .flatten();
    if let Some(cookie) = &cookie {
        cookies.note(cookie);
    }
    let mut kept = shared.idle.take(&key);
    loop {
        let used_again = kept.is_some();
        let mut connection = match kept.take() {
            Some(connection) => {
                listening.reached(|reached| {
                    *reached = Reached {
                        was_open: true,
                        ..connection.reached.clone()
                    };
                });
                connection
            }
            None => {
                listening.opens();
                let limit = terms.limits.connect;
                connect(shared, &key, limit, whole, listening, lifecycle).await?
            }
        };
        lifecycle.sending();
        match ask(
            &mut connection,
            outgoing,
            cookie.as_deref(),
            whole,
            listening,
            lifecycle,
        )
        .await
        {
            Ok((response, sent)) => {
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

/// A task that ends when nobody waits for it.
struct Task<T>(JoinHandle<T>);

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Opens a connection in a task of its own: verifying a certificate can block its thread for
/// seconds on Windows, and neither a limit nor a cancel waits for that (ADR-003).
async fn connect(
    shared: &Shared,
    key: &Key,
    limit: Duration,
    whole: Option<Deadline>,
    listening: &Listening,
    lifecycle: &Arc<Lifecycle>,
) -> Result<Connection, SendError> {
    let deadline = [Deadline::new(Limit::Connect, limit, lifecycle), whole]
        .into_iter()
        .flatten()
        .min_by_key(|deadline| {
            let due = deadline.due(lifecycle);
            (due.is_none(), due)
        });
    let started = std::time::Instant::now();
    let mut task = Task(tokio::spawn(open(
        key.clone(),
        shared.routes.clone(),
        shared.tls.clone(),
        lifecycle.clone(),
        listening.clone(),
    )));
    match Deadline::hold(deadline, lifecycle, &mut task.0).await {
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
    cookie: Option<&str>,
    whole: Option<Deadline>,
    listening: &Listening,
    lifecycle: &Lifecycle,
) -> Result<(Response<Incoming>, Sent), NotAnswered> {
    let (upload, sent) = Upload::new(outgoing.body.clone());
    let internal = |_| {
        let error = SendError::new(Phase::Upload, SendProblem::Internal);
        NotAnswered::Failed(error.unsent())
    };
    let request = write(outgoing, cookie, &connection.sender, upload).map_err(internal)?;
    listening.sends(&outgoing.body, &sent);
    let answered = match &mut connection.sender {
        Sender::Http1(sender) => {
            connection.tap.open(listening);
            Deadline::hold(whole, lifecycle, sender.try_send_request(request)).await
        }
        Sender::Http2(sender, pulse) => {
            pulse.asks();
            let lines = by_http2(&request);
            let answered = Deadline::hold(whole, lifecycle, sender.try_send_request(request)).await;
            if !matches!(&answered, Ok(Err(error)) if error.message().is_some()) {
                listening.sent(lines);
            }
            if let Ok(Ok(response)) = &answered {
                listening.came(response);
            }
            answered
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
/// both from the whole address.
fn write(
    outgoing: &Outgoing,
    cookie: Option<&str>,
    sender: &Sender,
    upload: Upload,
) -> Result<Request<Upload>, hyper::http::Error> {
    let request = Request::builder().method(outgoing.method.clone());
    let mut request = match sender {
        Sender::Http1(_) => request
            .uri(Uri::from(outgoing.target.clone()))
            .header(HOST, HeaderValue::from_str(outgoing.authority.as_str())?),
        Sender::Http2(..) => request.uri(outgoing.whole()?),
    };
    if let Some(headers) = request.headers_mut() {
        for (name, value) in &outgoing.headers {
            headers.append(name, value.clone());
        }
        if let Some(cookie) = cookie {
            let mut cookie = HeaderValue::from_bytes(cookie.as_bytes())?;
            // By HTTP/2 it is not kept in what both sides remember of the headers.
            cookie.set_sensitive(true);
            headers.insert(COOKIE, cookie);
        }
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
