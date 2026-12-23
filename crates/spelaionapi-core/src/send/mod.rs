//! Sending a request (ADR-003): once, by a connection of ours, each part with its time, its limit
//! and its error. Nothing here sends anything again on its own.
//!
//! It takes a request with nothing left to replace: variables, credentials and trust are decided
//! before. An answer that points somewhere else is an answer: it is not followed here.

mod auth_secret;
mod connect;
mod content;
mod draft;
mod error;
mod idle;
mod lifecycle;
mod outgoing;
mod payload;
mod pulse;
mod receive;
#[cfg(test)]
mod tests;
mod tls;
mod tls_certificate;

use std::sync::Arc;
use std::time::Duration;

use hyper::body::Incoming;
use hyper::client::conn::TrySendError;
use hyper::header::{HOST, HeaderValue};
use hyper::{Request, Response, Uri};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::body::Body;
use connect::{Connection, Sender, has_too_many, open};
use error::chain;
use idle::{Idle, Key};
use lifecycle::Lifecycle;
use payload::{Sent, Upload};
use receive::{head_of, receive};
use tls::TlsConfigs;

pub(crate) use auth_secret::secrets_of;
pub(crate) use content::{sent_parts, written_form};
pub use draft::{Draft, DraftProblem};
pub(crate) use draft::{Uses, as_it_reads};
pub use error::{Arrival, Limit, SendError, SendProblem, TlsProblem, Unreached};
pub use lifecycle::{ConnectPhase, Failure, Phase, SendState, Timings};
pub use outgoing::{Outgoing, OutgoingProblem};
pub use payload::Payload;
pub use receive::{Answer, Head, HttpVersion};
pub use rustls::pki_types::{CertificateDer, PrivateKeyDer};
pub use tls::{ClientIdentity, IdentityProblem, TlsSettings};

/// How a request is sent: what its environment and its own options decide.
#[derive(Debug, Clone, Default)]
pub struct Terms {
    /// The environment it is sent in, by its id. A connection opened in one is never used in
    /// another.
    pub environment: Option<String>,
    pub tls: TlsSettings,
    pub limits: Limits,
}

/// How long a send may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// To open the connection, TLS included.
    pub connect: Duration,
    /// The whole send. `None`: as long as it takes, and the person can cancel it.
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

/// Sends requests, and keeps connections open between them. Clones share those connections.
#[derive(Clone, Default)]
pub struct Client {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    idle: Arc<Idle>,
    tls: Arc<TlsConfigs>,
}

/// A send under way. Dropping it cancels it.
#[derive(Debug)]
pub struct Sending {
    states: watch::Receiver<SendState>,
    /// The send ends when this is dropped.
    cancel: Option<oneshot::Sender<()>>,
    unverified: bool,
}

impl Client {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sends `outgoing`, once. It needs a tokio runtime.
    pub fn send(&self, outgoing: Outgoing, terms: Terms) -> Sending {
        let (lifecycle, states) = Lifecycle::new();
        let (cancel, cancelled) = oneshot::channel::<()>();
        let unverified = terms.is_unverified(&outgoing);
        let shared = self.shared.clone();
        tokio::spawn(async move {
            let lifecycle = Arc::new(lifecycle);
            tokio::select! {
                biased;
                _ = cancelled => lifecycle.cancelled(),
                () = run(&shared, outgoing, terms, &lifecycle) => {}
            }
        });
        let cancel = Some(cancel);
        Sending {
            states,
            cancel,
            unverified,
        }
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
}

/// A time limit that passed.
struct Passed(Deadline);

impl Deadline {
    /// `None` when it is further than time can be counted.
    fn new(limit: Limit, after: Duration) -> Option<Self> {
        let at = Instant::now().checked_add(after)?;
        Some(Self { limit, after, at })
    }

    async fn hold<T>(deadline: Option<Self>, work: impl Future<Output = T>) -> Result<T, Passed> {
        match deadline {
            None => Ok(work.await),
            Some(deadline) => tokio::time::timeout_at(deadline.at, work)
                .await
                .map_err(|_| Passed(deadline)),
        }
    }
}

impl Passed {
    fn error(&self, phase: Phase) -> SendError {
        let Self(Deadline { limit, after, .. }) = *self;
        SendError::new(phase, SendProblem::TimedOut { limit, after })
    }
}

async fn run(shared: &Shared, outgoing: Outgoing, terms: Terms, lifecycle: &Arc<Lifecycle>) {
    let whole = terms
        .limits
        .whole
        .and_then(|after| Deadline::new(Limit::Whole, after));
    match exchange(shared, &outgoing, &terms, whole, lifecycle).await {
        Ok((head, body, received)) => {
            lifecycle.done(|timings| Answer::new(head, body, received, timings));
        }
        Err(error) => lifecycle.failed(error),
    }
}

async fn exchange(
    shared: &Shared,
    outgoing: &Outgoing,
    terms: &Terms,
    whole: Option<Deadline>,
    lifecycle: &Arc<Lifecycle>,
) -> Result<(Arc<Head>, Body, u64), SendError> {
    let key = Key {
        environment: terms.environment.clone(),
        server: outgoing.server.clone(),
        tls: terms.tls.clone(),
    };
    let mut kept = shared.idle.take(&key);
    let (response, sent, connection) = loop {
        let used_again = kept.is_some();
        let mut connection = match kept.take() {
            Some(connection) => connection,
            None => connect(shared, &key, terms.limits.connect, whole, lifecycle).await?,
        };
        lifecycle.sending();
        match ask(&mut connection, outgoing, whole, lifecycle).await {
            Ok((response, sent)) => break (response, sent, connection),
            // The only way round this loop, and only once: a connection that was open had
            // closed, and hyper gave the request back with not a byte of it written. What goes
            // by the new one is the first send.
            Err(NotAnswered::GivenBack(_)) if used_again => {}
            Err(NotAnswered::GivenBack(error)) => return Err(error.unsent()),
            Err(NotAnswered::Failed(error)) => return Err(error),
        }
    };
    let head = Arc::new(head_of(&response));
    lifecycle.answered(head.clone());
    let received = receive(response.into_body(), &head, lifecycle, whole).await;
    // The server had started to answer, and the rest of the body could not be read.
    let (body, received) = received.map_err(|error| match sent.problem() {
        Some(problem) => SendError { problem, ..error },
        None => error,
    })?;
    shared.idle.keep(key, connection).await;
    Ok((head, body, received))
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
    lifecycle: &Arc<Lifecycle>,
) -> Result<Connection, SendError> {
    let deadline = [Deadline::new(Limit::Connect, limit), whole]
        .into_iter()
        .flatten()
        .min_by_key(|deadline| deadline.at);
    let mut task = Task(tokio::spawn(open(
        key.server.clone(),
        key.tls.clone(),
        shared.tls.clone(),
        lifecycle.clone(),
    )));
    match Deadline::hold(deadline, &mut task.0).await {
        Ok(Ok(opened)) => opened,
        // It panicked.
        Ok(Err(_)) => Err(SendError::new(lifecycle.phase(), SendProblem::Internal)),
        Err(passed) => Err(passed.error(lifecycle.phase())),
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
    whole: Option<Deadline>,
    lifecycle: &Lifecycle,
) -> Result<(Response<Incoming>, Sent), NotAnswered> {
    let (upload, sent) = Upload::new(outgoing.body.clone());
    let internal = |_| {
        let error = SendError::new(Phase::Upload, SendProblem::Internal);
        NotAnswered::Failed(error.unsent())
    };
    let request = write(outgoing, &connection.sender, upload).map_err(internal)?;
    let answered = match &mut connection.sender {
        Sender::Http1(sender) => Deadline::hold(whole, sender.try_send_request(request)).await,
        Sender::Http2(sender, pulse) => {
            pulse.asks();
            Deadline::hold(whole, sender.try_send_request(request)).await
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
