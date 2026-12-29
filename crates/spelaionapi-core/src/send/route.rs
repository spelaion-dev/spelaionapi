//! The way to a server through the proxy and the SSH hops of a network profile (ADR-003), or
//! through the person's own proxy (`proxy`), opened by `spelaion-transport`. It is kept open
//! between sends, as connections are, so that nobody is asked for the same password at each one:
//! only for the same environment and the same profile, or for the same proxy.
//!
//! What goes in the clear by the person's HTTP proxy is asked of the proxy itself, as a browser
//! does, since few let anybody through to a port that is not of TLS. The password of the proxy
//! goes with it to the proxy, and by no other connection.
//!
//! A password is kept in the keychain only once it let somebody in, and one from there that did not
//! is asked for the next time.
//!
//! The keys of the hops are checked there. A changed one is an error that nothing here answers.

use std::fmt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hyper::header::HeaderValue;
use spelaion_files::keychain::{self, Keychain};
use spelaion_files::keychain_names::key_passphrase;
use spelaion_files::profiles::ProfileFile;
use spelaion_files::{Secret, is_hidden_char};
use spelaion_transport as transport;
use spelaion_transport::{
    AuthAttempt, ByteStream, ConnectionState, HostInfo, Interaction, KeyPassphraseAnswer,
    KnownHosts, PasswordAnswer, ProxyFailure, ProxyKind, RouteSpec, RouteStage, SecretRequest,
    Target, TransportError,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

use super::connect::reach;
use super::error::{SendError, SendProblem, chain};
use super::lifecycle::{Lifecycle, Phase};
use super::outgoing::{Outgoing, Server};
use super::route_error::{RouteError, RouteProblem, RouteStep};
use super::route_questions::{RouteAnswer, RouteQuestion};
use super::way::Way;
use crate::known_secrets::KnownSecrets;
use crate::proxy::{ProxyProblem, ProxySource, ProxyType, with_port};

/// How long one waits for another send.
const KEPT: Duration = Duration::from_secs(5 * 60);

/// The most characters that are shown of a text that a server wrote.
const MOST_TOLD: usize = 500;

/// A network profile ready to be gone through, or the person's proxy, with the secrets that could
/// be read. Two are equal when they are the same way, whatever their secrets are worth: one that is
/// open goes on.
#[derive(Clone)]
pub struct Route {
    parts: Arc<RouteParts>,
}

pub(crate) struct RouteParts {
    /// The profile's file, or what tells it from any other.
    pub id: String,
    pub way: Way,
    /// The profile, with nothing left to replace. `None`: it is the person's proxy.
    pub says: Option<ProfileFile>,
    pub spec: RouteSpec,
    pub known_hosts: KnownHosts,
    /// The entries of the person's own files that say that a key is revoked: with one more, what
    /// is open may go by a server that is not to be trusted.
    pub revoked: Vec<String>,
    /// Where the password is kept, or can be: the proxy's, and each hop's.
    pub proxy_entry: Option<String>,
    pub hop_entries: Vec<Option<String>>,
    pub keychain: Arc<dyn Keychain>,
}

/// The person's proxy, to go through it.
pub(crate) struct ProxyPart {
    pub kind: ProxyType,
    pub host: String,
    pub port: u16,
    pub from: ProxySource,
    pub user: Option<String>,
    /// The one that is written with where the proxy is.
    pub password: Option<Secret>,
    /// Where its password is kept, or can be.
    pub entry: Option<String>,
    pub keychain: Arc<dyn Keychain>,
}

impl Route {
    pub(crate) fn by_proxy(part: ProxyPart) -> Self {
        let ProxyPart {
            kind,
            host,
            port,
            from,
            user,
            password,
            entry,
            keychain,
        } = part;
        let who = user.as_deref().unwrap_or_default();
        let spec = transport::ProxySpec {
            kind: match kind {
                ProxyType::Http => ProxyKind::Http,
                ProxyType::Socks5 => ProxyKind::Socks5,
                ProxyType::Socks4 => ProxyKind::Socks4,
            },
            host: host.clone(),
            port,
            password: password.as_ref().map(theirs),
            user: user.clone(),
        };
        Self::from(RouteParts {
            id: format!("{kind}://{who}@{}", with_port(&host, port)),
            way: Way::Proxy {
                kind,
                host,
                port,
                from,
            },
            says: None,
            spec: RouteSpec {
                proxy: Some(spec),
                ..RouteSpec::default()
            },
            // It has no SSH server.
            known_hosts: KnownHosts {
                team_files: Vec::new(),
                user_file: None,
                app_file: PathBuf::new(),
            },
            revoked: Vec::new(),
            proxy_entry: entry,
            hop_entries: Vec::new(),
            keychain,
        })
    }

    pub(crate) fn way(&self) -> Way {
        self.parts.way.clone()
    }

    /// Whether `outgoing` is asked of the proxy itself, and not of the server through it. The
    /// proxy says the `Host` by the address, so one that says its own goes through.
    pub(super) fn forwards(&self, outgoing: &Outgoing) -> bool {
        let is_http = matches!(
            self.parts.way,
            Way::Proxy {
                kind: ProxyType::Http,
                ..
            }
        );
        is_http && !outgoing.is_secure() && outgoing.said_to() == Some(outgoing.sent_to())
    }

    /// The environment that what is open is for. The person's proxy is the same in all of them.
    fn of<'a>(&self, environment: &'a Option<String>) -> Option<&'a String> {
        environment.as_ref().filter(|_| !self.parts.is_persons())
    }
}

impl RouteParts {
    /// Whether it is the person's proxy, and no network profile.
    fn is_persons(&self) -> bool {
        match self.way {
            Way::Proxy { .. } => true,
            Way::Profile { .. } | Way::Directly => false,
        }
    }

    /// `proxy.test:3128`, as the errors name it.
    fn proxy(&self) -> String {
        let proxy = self.spec.proxy.as_ref();
        proxy.map_or_else(String::new, |proxy| with_port(&proxy.host, proxy.port))
    }

    /// What it says, with the password that the keychain has of the person's proxy. The ones of a
    /// profile were read before.
    async fn whole_spec(&self) -> RouteSpec {
        let mut spec = self.spec.clone();
        if self.is_persons()
            && let Some(proxy) = &mut spec.proxy
            && proxy.password.is_none()
            && let Some(entry) = self.proxy_entry.clone()
        {
            let kept = self.with_keychain(move |keychain| keychain.get(&entry).ok().flatten());
            proxy.password = kept.await.as_ref().map(theirs);
        }
        spec
    }

    /// The person's proxy does not take who goes by it.
    fn refusal(&self) -> SendError {
        let user = self
            .spec
            .proxy
            .as_ref()
            .and_then(|proxy| proxy.user.clone());
        let proxy = self.proxy();
        let problem = match user {
            Some(user) => ProxyProblem::NotLetIn { proxy, user },
            None => ProxyProblem::AsksWho { proxy },
        };
        SendError::new(Phase::Route, SendProblem::Proxy(problem))
    }

    /// The person's proxy itself failed.
    fn broken(&self, detail: String) -> SendError {
        let error = RouteError {
            step: RouteStep::Proxy,
            host: self.proxy(),
            problem: RouteProblem::Other { detail },
        };
        SendError::new(Phase::Route, SendProblem::Route(error))
    }

    /// Does `work` with the keychain, which may ask to be unlocked. One that fails is as one that
    /// has nothing: the person is asked.
    async fn with_keychain<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn Keychain) -> Option<T> + Send + 'static,
    ) -> Option<T> {
        let keychain = self.keychain.clone();
        let work = move || work(keychain.as_ref());
        tokio::task::spawn_blocking(work).await.ok().flatten()
    }

    async fn remember(&self, entry: Option<String>, secret: &Secret) {
        let Some(entry) = entry else { return };
        let secret = secret.clone();
        self.with_keychain(move |keychain| keychain::remember(keychain, &entry, &secret).ok())
            .await;
    }

    /// Whether the password of its proxy is only checked when something goes by it.
    fn checks_proxy_late(&self) -> bool {
        let proxy = self.spec.proxy.as_ref();
        self.spec.hops.is_empty() && proxy.is_some_and(|proxy| proxy.kind == ProxyKind::Http)
    }
}

/// The passwords of the keychain that did not let anybody in, by their entry. They stay there,
/// and are not used again: the person is asked.
#[derive(Default)]
struct Refused(Mutex<Vec<(String, transport::Secret)>>);

impl Refused {
    fn all(&self) -> MutexGuard<'_, Vec<(String, transport::Secret)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, entry: Option<&String>, password: Option<&transport::Secret>) {
        let (Some(entry), Some(password)) = (entry, password) else {
            return;
        };
        let mut all = self.all();
        all.retain(|(of, _)| of != entry);
        all.push((entry.clone(), password.clone()));
    }

    /// One that was refused with a code that was wrong may be right after all.
    fn accepted(&self, entry: Option<&String>) {
        self.all().retain(|(of, _)| Some(of) != entry);
    }

    /// `spec`, which is what `parts` says, without them.
    fn left_out(&self, parts: &RouteParts, mut spec: RouteSpec) -> RouteSpec {
        let all = self.all();
        let forget = |entry: Option<&String>, password: &mut Option<transport::Secret>| {
            let is_it = |(of, refused): &(String, transport::Secret)| {
                Some(of) == entry && password.as_ref() == Some(refused)
            };
            if all.iter().any(is_it) {
                *password = None;
            }
        };
        if let Some(proxy) = &mut spec.proxy {
            forget(parts.proxy_entry.as_ref(), &mut proxy.password);
        }
        for (hop, entry) in spec.hops.iter_mut().zip(&parts.hop_entries) {
            forget(entry.as_ref(), &mut hop.password);
        }
        spec
    }

    /// Notes which password of `spec`, if any, `error` says that is wrong.
    fn note(&self, error: &TransportError, parts: &RouteParts, spec: &RouteSpec) {
        match error {
            TransportError::Auth { hop, tried, .. } if tried.contains(&AuthAttempt::Password) => {
                let entry = parts.hop_entries.get(*hop).and_then(Option::as_ref);
                let password = spec.hops.get(*hop).and_then(|hop| hop.password.as_ref());
                self.add(entry, password);
            }
            error if is_proxy_refusal(error) => {
                // A SOCKS4 proxy takes none: without it, it would be gone through and not asked.
                let proxy = spec.proxy.as_ref();
                let proxy = proxy.filter(|proxy| proxy.kind != ProxyKind::Socks4);
                let password = proxy.and_then(|proxy| proxy.password.as_ref());
                self.add(parts.proxy_entry.as_ref(), password);
            }
            _ => {}
        }
    }
}

fn is_proxy_refusal(error: &TransportError) -> bool {
    matches!(
        error,
        TransportError::Proxy {
            failure: ProxyFailure::Rejected,
            ..
        }
    )
}

impl From<RouteParts> for Route {
    fn from(parts: RouteParts) -> Self {
        Self {
            parts: Arc::new(parts),
        }
    }
}

impl PartialEq for Route {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (&*self.parts, &*other.parts);
        a.id == b.id
            && a.way == b.way
            && a.says == b.says
            && a.known_hosts.team_files == b.known_hosts.team_files
            && a.known_hosts.app_file == b.known_hosts.app_file
            && a.revoked == b.revoked
    }
}

impl Eq for Route {}

impl fmt::Debug for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Route").field(&self.parts.id).finish()
    }
}

/// A way that is open.
#[derive(Clone)]
pub(super) struct Opened {
    way: Arc<transport::Route>,
    parts: Arc<RouteParts>,
    /// What it was opened with.
    spec: Arc<RouteSpec>,
    /// Who goes by its proxy, with the password that it was told.
    credential: Option<Arc<Credential>>,
    /// The proxy's password that the person wants kept, while nothing has gone by it.
    unchecked: Arc<Mutex<Option<Secret>>>,
}

/// It has no `Debug`.
pub(super) struct Credential {
    pub user: String,
    pub password: Secret,
}

impl Credential {
    /// Of `spec`'s proxy, with the password that the person typed if there was none.
    fn of(spec: &RouteSpec, typed: Option<&Secret>) -> Option<Arc<Self>> {
        let proxy = spec.proxy.as_ref()?;
        let password = proxy.password.as_ref().map(ours);
        Some(Arc::new(Self {
            user: proxy.user.clone()?,
            password: password.or_else(|| typed.cloned())?,
        }))
    }

    /// What the proxy is told, which only it is.
    pub fn header(&self) -> Option<HeaderValue> {
        let pair = format!("{}:{}", self.user, self.password.expose());
        let mut value = HeaderValue::try_from(format!("Basic {}", STANDARD.encode(pair))).ok()?;
        value.set_sensitive(true);
        Some(value)
    }

    /// `text`, which a proxy wrote, without it: it may repeat what it was told.
    fn out_of(&self, text: &str) -> String {
        let mut known = KnownSecrets::default();
        known.add_basic(&self.user, self.password.expose());
        if known.can_be_found() {
            known.out_of(text)
        } else {
            String::new()
        }
    }
}

impl Opened {
    fn is_up(&self) -> bool {
        *self.way.state().borrow() == ConnectionState::Up
    }

    pub fn credential(&self) -> Option<&Credential> {
        self.credential.as_deref()
    }

    /// What a proxy wrote, without the password that it was told.
    fn told_by_proxy(&self, text: &str) -> String {
        let credential = self.credential();
        credential.map_or_else(|| text.to_owned(), |credential| credential.out_of(text))
    }
}

impl Routes {
    /// A connection to `server` from the far end of `opened`, where its name means something.
    pub async fn stream(&self, opened: &Opened, server: &Server) -> Result<Carried, SendError> {
        let target = Target {
            host: server.name(),
            port: server.port,
        };
        let stream = opened.way.stream(&target).await;
        if let Err(error) = &stream
            && is_proxy_refusal(error)
        {
            self.not_let_in(opened);
        }
        let stream = stream.map_err(|error| Self::not_reached(error, opened, server))?;
        self.let_in(opened).await;
        Ok(Carried {
            stream,
            _way: opened.way.clone(),
        })
    }

    fn not_reached(error: TransportError, opened: &Opened, server: &Server) -> SendError {
        let (host, port) = (server.name(), server.port);
        let problem = match error {
            error if opened.parts.is_persons() && is_proxy_refusal(&error) => {
                return opened.parts.refusal();
            }
            TransportError::Proxy {
                message, failure, ..
            } if opened.parts.is_persons() => {
                let detail = opened.told_by_proxy(&message);
                if failure != ProxyFailure::Target {
                    return opened.parts.broken(detail);
                }
                SendProblem::NotReachedFromProxy {
                    proxy: opened.parts.proxy(),
                    host,
                    port,
                    detail,
                }
            }
            error => {
                let detail = match error {
                    TransportError::Target { message, .. } => message,
                    error => error.to_string(),
                };
                let detail = opened.told_by_proxy(&detail);
                SendProblem::NotReachedFromRoute { host, port, detail }
            }
        };
        SendError::new(Phase::Tcp, problem)
    }

    /// A connection to the proxy of `opened` itself, to ask it for what goes in the clear.
    pub async fn to_proxy(&self, opened: &Opened) -> Result<TcpStream, SendError> {
        let Some(proxy) = &opened.spec.proxy else {
            return Err(SendError::new(Phase::Route, SendProblem::Internal));
        };
        let reached = reach(&proxy.host, proxy.port).await;
        reached.map_err(|error| {
            let detail = format!("could not reach the proxy: {}", chain(&error));
            opened.parts.broken(detail)
        })
    }

    /// The proxy of `opened` answered what was asked of it: whether it let who asked in.
    pub async fn answered(&self, opened: &Opened, let_in: bool) -> Result<(), SendError> {
        if let_in {
            self.let_in(opened).await;
            Ok(())
        } else {
            self.not_let_in(opened);
            Err(opened.parts.refusal())
        }
    }

    /// The proxy of `opened` took its password: it is kept, if the person wants.
    async fn let_in(&self, opened: &Opened) {
        let unchecked = opened.unchecked.lock();
        let password = unchecked.unwrap_or_else(PoisonError::into_inner).take();
        if let Some(password) = password {
            let entry = opened.parts.proxy_entry.clone();
            self.refused.accepted(entry.as_ref());
            opened.parts.remember(entry, &password).await;
        }
    }

    /// It did not. The next send opens another way, and asks.
    fn not_let_in(&self, opened: &Opened) {
        // Also one that the person typed: by now it may be the one that is kept.
        let password = opened.credential().map(|own| theirs(&own.password));
        let entry = opened.parts.proxy_entry.as_ref();
        self.refused.add(entry, password.as_ref());
        self.alive()
            .retain(|one| !Arc::ptr_eq(&one.opened.way, &opened.way));
    }
}

/// A connection by a way, which is open for at least as long.
pub(super) struct Carried {
    stream: ByteStream,
    _way: Arc<transport::Route>,
}

impl AsyncRead for Carried {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        into: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, into)
    }
}

impl AsyncWrite for Carried {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        from: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(context, from)
    }

    fn poll_flush(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

struct Kept {
    environment: Option<String>,
    route: Route,
    opened: Opened,
    opened_at: Instant,
    since: Instant,
}

/// The ways that are kept open.
#[derive(Default)]
pub(super) struct Routes {
    kept: Mutex<Vec<Kept>>,
    refused: Arc<Refused>,
}

impl Routes {
    /// The ones that can still be used. The rest are let go: each closes when nothing goes by it.
    fn alive(&self) -> MutexGuard<'_, Vec<Kept>> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|one| one.since.elapsed() < KEPT && one.opened.is_up());
        kept
    }

    pub fn take(&self, environment: &Option<String>, route: &Route) -> Option<Opened> {
        let mut kept = self.alive();
        let environment = route.of(environment);
        let is_it =
            |one: &&mut Kept| one.environment.as_ref() == environment && one.route == *route;
        let one = kept.iter_mut().find(is_it)?;
        one.since = Instant::now();
        Some(one.opened.clone())
    }

    /// Lets go of the way of `route` that was already open at `started`: a server was asked for by
    /// it, and no answer came. One that goes by its proxy alone has nothing open to be lost.
    pub fn silent(&self, environment: &Option<String>, route: &Route, started: Instant) {
        let environment = route.of(environment);
        self.alive().retain(|one| {
            one.environment.as_ref() != environment
                || one.route != *route
                || one.opened_at > started
                || one.route.parts.spec.hops.is_empty()
        });
    }

    /// Opens `route`, asking the person by `lifecycle` what it needs, and keeps it.
    pub async fn open(
        self: &Arc<Self>,
        environment: &Option<String>,
        route: &Route,
        lifecycle: &Arc<Lifecycle>,
    ) -> Result<Opened, SendError> {
        let parts = &route.parts;
        let person = Arc::new(Person {
            lifecycle: lifecycle.clone(),
            parts: parts.clone(),
            refused: self.refused.clone(),
            proxy_password: Mutex::default(),
        });
        let spec = self.refused.left_out(parts, parts.whole_spec().await);
        let stage = Mutex::new(RouteStage::Hop(0));
        let observe = |now| *stage.lock().unwrap_or_else(PoisonError::into_inner) = now;
        // It is large, and this is deep in others.
        let opening = Box::pin(transport::Route::connect_observed(
            &spec,
            &parts.known_hosts,
            person.clone(),
            &observe,
        ));
        let opened = opening.await.map_err(|error| {
            let at = *stage.lock().unwrap_or_else(PoisonError::into_inner);
            self.refused.note(&error, parts, &spec);
            if parts.is_persons() && is_proxy_refusal(&error) {
                return parts.refusal();
            }
            let error = RouteError::of(error, step(&spec, at));
            SendError::new(Phase::Route, SendProblem::Route(error))
        })?;
        let typed = person.proxy_password();
        let credential = Credential::of(&spec, typed.as_ref().map(|(password, _)| password));
        let mut unchecked = typed.and_then(|(password, keep)| keep.then_some(password));
        if !parts.checks_proxy_late()
            && let Some(password) = unchecked.take()
        {
            self.refused.accepted(parts.proxy_entry.as_ref());
            parts.remember(parts.proxy_entry.clone(), &password).await;
        }
        let opened = Opened {
            way: Arc::new(opened),
            parts: parts.clone(),
            spec: Arc::new(spec),
            credential,
            unchecked: Arc::new(Mutex::new(unchecked)),
        };
        let now = Instant::now();
        self.alive().push(Kept {
            environment: route.of(environment).cloned(),
            route: route.clone(),
            opened: opened.clone(),
            opened_at: now,
            since: now,
        });
        // So that the last one is closed too, with no other send to do it.
        let routes = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Some(routes) = routes.upgrade() {
                if routes.alive().is_empty() {
                    return;
                }
                drop(routes);
                tokio::time::sleep(KEPT / 5).await;
            }
        });
        Ok(opened)
    }
}

fn step(spec: &RouteSpec, stage: RouteStage) -> (RouteStep, String) {
    match stage {
        RouteStage::Proxy => {
            let proxy = spec.proxy.as_ref();
            let host = proxy.map(|proxy| proxy.host.clone()).unwrap_or_default();
            (RouteStep::Proxy, host)
        }
        RouteStage::Hop(hop) => {
            let host = spec.hops.get(hop).map(|hop| hop.host.clone());
            (RouteStep::Hop(hop + 1), host.unwrap_or_default())
        }
    }
}

/// Who answers what the transport asks.
struct Person {
    lifecycle: Arc<Lifecycle>,
    parts: Arc<RouteParts>,
    refused: Arc<Refused>,
    /// The one that they typed, and whether they want it kept once the proxy takes it.
    proxy_password: Mutex<Option<(Secret, bool)>>,
}

impl Person {
    async fn asked(&self, question: RouteQuestion) -> Option<(Secret, bool)> {
        match self.lifecycle.ask(question).await {
            RouteAnswer::Text { secret, keep } => Some((secret, keep)),
            RouteAnswer::Yes | RouteAnswer::No => None,
        }
    }

    fn proxy_password(&self) -> Option<(Secret, bool)> {
        let password = self.proxy_password.lock();
        password.unwrap_or_else(PoisonError::into_inner).take()
    }

    fn hop_entry(&self, hop: usize) -> Option<String> {
        self.parts.hop_entries.get(hop).cloned().flatten()
    }
}

fn theirs(secret: &Secret) -> transport::Secret {
    transport::Secret::new(secret.expose())
}

fn ours(secret: &transport::Secret) -> Secret {
    Secret::new(secret.expose())
}

/// What a server wrote, without what would hide a part of it, and no longer than can be read: the
/// field and the buttons go after it.
fn told(text: &str) -> String {
    let is_shown = |c: &char| *c == '\n' || !is_hidden_char(*c);
    let mut shown = text.chars().filter(is_shown);
    let mut told: String = shown.by_ref().take(MOST_TOLD).collect();
    if shown.next().is_some() {
        told.push('…');
    }
    told
}

#[async_trait]
impl Interaction for Person {
    async fn confirm_unknown_host(&self, host: &HostInfo) -> bool {
        let question = RouteQuestion::UnknownHost {
            hop: host.hop + 1,
            host: host.host.clone(),
            port: host.port,
            algorithm: host.algorithm.clone(),
            fingerprint: host.fingerprint.clone(),
        };
        match self.lifecycle.ask(question).await {
            RouteAnswer::Yes => true,
            RouteAnswer::Text { .. } | RouteAnswer::No => false,
        }
    }

    async fn ask_secret(&self, request: &SecretRequest) -> Option<transport::Secret> {
        let question = match request.clone() {
            SecretRequest::KeyPassphrase {
                hop,
                path,
                retry,
                can_remember,
            } => RouteQuestion::Passphrase {
                hop: hop + 1,
                file: path,
                again: retry,
                can_be_kept: can_remember,
            },
            SecretRequest::Password {
                hop,
                user,
                host,
                can_remember,
            } => RouteQuestion::Password {
                hop: hop + 1,
                user,
                host,
                can_be_kept: can_remember,
            },
            SecretRequest::ProxyPassword { user, host } => {
                let question = RouteQuestion::ProxyPassword {
                    user,
                    // Whole, since nobody wrote it in a profile: they say to whom it is told.
                    host: if self.parts.is_persons() {
                        self.parts.proxy()
                    } else {
                        host
                    },
                    can_be_kept: self.parts.proxy_entry.is_some(),
                };
                let (secret, keep) = self.asked(question).await?;
                let typed = self.proxy_password.lock();
                *typed.unwrap_or_else(PoisonError::into_inner) = Some((secret.clone(), keep));
                return Some(theirs(&secret));
            }
            SecretRequest::Challenge {
                hop,
                host,
                instructions,
                prompt,
                echo,
            } => RouteQuestion::Challenge {
                hop: hop + 1,
                host,
                instructions: told(&instructions),
                prompt: told(&prompt),
                echo,
            },
        };
        let (secret, _) = self.asked(question).await?;
        Some(theirs(&secret))
    }

    async fn ask_key_passphrase(&self, request: &SecretRequest) -> Option<KeyPassphraseAnswer> {
        let SecretRequest::KeyPassphrase {
            hop,
            path,
            retry,
            can_remember,
        } = request.clone()
        else {
            return None;
        };
        let question = RouteQuestion::Passphrase {
            hop: hop + 1,
            file: path,
            again: retry,
            can_be_kept: can_remember,
        };
        let (passphrase, keep) = self.asked(question).await?;
        Some(KeyPassphraseAnswer {
            passphrase: theirs(&passphrase),
            remember: keep && can_remember,
        })
    }

    fn passphrases_kept(&self) -> bool {
        self.parts.keychain.available()
    }

    async fn remembered_passphrase(&self, key: &Path) -> Option<transport::Secret> {
        let entry = key_passphrase(key).ok()?;
        let kept = self
            .parts
            .with_keychain(move |keychain| keychain.get(&entry).ok().flatten())
            .await?;
        Some(theirs(&kept))
    }

    async fn remember_passphrase(&self, key: &Path, passphrase: &transport::Secret) {
        let entry = key_passphrase(key).ok();
        self.parts.remember(entry, &ours(passphrase)).await;
    }

    async fn forget_passphrase(&self, key: &Path) {
        let Ok(entry) = key_passphrase(key) else {
            return;
        };
        self.parts
            .with_keychain(move |keychain| keychain::forget(keychain, &entry, &[]).ok())
            .await;
    }

    async fn ask_password(&self, request: &SecretRequest) -> Option<PasswordAnswer> {
        let SecretRequest::Password {
            hop,
            user,
            host,
            can_remember,
        } = request.clone()
        else {
            return None;
        };
        let question = RouteQuestion::Password {
            hop: hop + 1,
            user,
            host,
            can_be_kept: can_remember,
        };
        let (password, keep) = self.asked(question).await?;
        Some(PasswordAnswer {
            password: theirs(&password),
            remember: keep && can_remember,
        })
    }

    fn password_kept(&self, hop: usize) -> bool {
        self.hop_entry(hop).is_some()
    }

    async fn remember_password(&self, hop: usize, password: &transport::Secret) {
        let entry = self.hop_entry(hop);
        self.refused.accepted(entry.as_ref());
        self.parts.remember(entry, &ours(password)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_of_a_server_leaves_room_for_the_answer() {
        assert_eq!(told("a\u{202e}b\nc"), "ab\nc");
        assert_eq!(told(&"ñ".repeat(MOST_TOLD)).chars().count(), MOST_TOLD);
        let long = told(&"ñ".repeat(200_000));
        assert_eq!(long.chars().count(), MOST_TOLD + 1);
        assert!(long.ends_with('…'));
    }
}
