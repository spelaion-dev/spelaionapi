//! The way to a server through the proxy and the SSH hops of a network profile (ADR-003), or
//! through the person's own proxy (`proxy`), opened by `spelaion-transport`. It is kept open
//! between sends, as connections are, so that nobody is asked for the same password at each one:
//! only for the same environment and the same profile, or for the same proxy.
//!
//! What goes in the clear by the person's HTTP proxy is asked of the proxy itself, as a browser
//! does, since few let anybody through to a port that is not of TLS. The password of the proxy
//! goes with it to the proxy, by no other connection, and only once it asks for it (`by_proxy`).
//!
//! A password is kept in the keychain only once it let somebody in, and one from there that did not
//! is asked for the next time.
//!
//! The keys of the hops are checked there. A changed one is an error that nothing here answers.

use std::fmt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use hyper::StatusCode;
use hyper::header::{HeaderValue, PROXY_AUTHORIZATION};
use spelaion_files::Secret;
use spelaion_files::keychain::{self, Keychain};
use spelaion_files::keychain_names::key_passphrase;
use spelaion_files::profiles::ProfileFile;
use spelaion_transport as transport;
use spelaion_transport::{
    AuthAttempt, ByteStream, ConnectionState, HostInfo, Interaction, KeyPassphraseAnswer,
    KnownHosts, PasswordAnswer, ProxyFailure, ProxyKind, RouteSpec, RouteStage, SecretRequest,
    Target, TransportError,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

use super::by_proxy::{Says, have_basic, says};
use super::connect::{Connection, reach};
use super::error::{SendError, SendProblem, chain};
use super::lifecycle::{ConnectPhase, Lifecycle, Phase};
use super::outgoing::{Outgoing, Server};
use super::route_error::{RouteError, RouteProblem, RouteStep};
use super::route_questions::{RouteAnswer, RouteQuestion, Said};
use super::sent_secrets::SentSecrets;
use super::way::Way;
use crate::proxy::{ProxyProblem, ProxySource, ProxyType, with_port};
use crate::unseen::is_unseen;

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

    /// Whether it is the person's HTTP proxy, which can say how it wants to be told who goes by it.
    fn can_say_how(&self) -> bool {
        let proxy = self.spec.proxy.as_ref();
        self.is_persons() && proxy.is_some_and(|proxy| proxy.kind == ProxyKind::Http)
    }

    /// Whether there is somebody to tell it of, once it asks.
    fn waits_to_be_asked(&self) -> bool {
        let proxy = self.spec.proxy.as_ref();
        self.can_say_how() && proxy.is_some_and(|proxy| proxy.user.is_some())
    }

    /// What it says, with nobody for its proxy to be told of.
    fn nobodys_spec(&self) -> RouteSpec {
        let mut spec = self.spec.clone();
        if let Some(proxy) = &mut spec.proxy {
            proxy.user = None;
            proxy.password = None;
        }
        spec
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

    /// The person's proxy only takes who goes by it in one of `ways`, and none is ours.
    fn asks_otherwise(&self, ways: Vec<String>) -> SendError {
        let proxy = self.proxy();
        let problem = ProxyProblem::AsksOtherwise { proxy, ways };
        SendError::new(Phase::Route, SendProblem::Proxy(problem))
    }

    /// A connection to its proxy itself.
    pub(super) async fn reach_proxy(&self) -> Result<TcpStream, SendError> {
        let Some(proxy) = &self.spec.proxy else {
            return Err(SendError::new(Phase::Route, SendProblem::Internal));
        };
        let reached = reach(&proxy.host, proxy.port).await;
        reached.map_err(|error| {
            let detail = format!("could not reach the proxy: {}", chain(&error));
            self.broken(detail)
        })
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
    /// Who goes by its proxy, with the password that it is told. `None`: nobody was asked for.
    credential: Option<Arc<Credential>>,
    /// All that its proxy and its hops were told, which they may repeat to any send.
    pub told: SentSecrets,
    standing: Arc<Mutex<Standing>>,
    /// How many times a server had been taken out of the known ones before it was opened, and has
    /// been by now.
    forgotten: u64,
    forgotten_now: Arc<AtomicU64>,
}

/// What its proxy has said of who goes by it.
enum Standing {
    /// Not that it does not take them. The password is one that the person wants kept, until it
    /// says yes.
    Good(Option<Secret>),
    /// Nothing more goes by it.
    Refused,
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
}

/// Notes in `told` all that `spec` has for its proxy and its hops to be told.
fn note(spec: &RouteSpec, told: &SentSecrets) {
    if let Some(proxy) = &spec.proxy
        && let Some(password) = &proxy.password
    {
        let user = proxy.user.as_deref().unwrap_or_default();
        told.note_proxy(user, &ours(password));
    }
    for password in spec.hops.iter().filter_map(|hop| hop.password.as_ref()) {
        told.note_hop(&ours(password));
    }
}

impl Opened {
    fn is_up(&self) -> bool {
        *self.way.state().borrow() == ConnectionState::Up && !self.is_refused()
    }

    fn standing(&self) -> MutexGuard<'_, Standing> {
        self.standing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether its proxy does not take who goes by it any more, or one of its servers is not known.
    pub fn is_refused(&self) -> bool {
        matches!(*self.standing(), Standing::Refused)
            || (!self.parts.spec.hops.is_empty()
                && self.forgotten_now.load(Ordering::SeqCst) != self.forgotten)
    }

    /// Why its proxy, which is the person's, did not let by who asked for `server`.
    async fn refusal(&self, server: &Server) -> SendError {
        // Only who was told of can be wrong.
        if self.credential.is_none()
            && self.parts.can_say_how()
            && let Ok(Says::Who(ways)) = says(&self.parts, server, false, None).await
        {
            return self.refusal_for(ways);
        }
        self.parts.refusal()
    }

    /// The same, when it has said that it wants to be told in one of `ways`.
    fn refusal_for(&self, ways: Vec<String>) -> SendError {
        if self.credential.is_none() && !have_basic(&ways) {
            self.parts.asks_otherwise(ways)
        } else {
            self.parts.refusal()
        }
    }

    pub fn credential(&self) -> Option<&Credential> {
        self.credential.as_deref()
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
            if opened.parts.is_persons() {
                return Err(opened.refusal(server).await);
            }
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
            TransportError::Proxy {
                message: detail,
                failure,
                ..
            } if opened.parts.is_persons() => {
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
                SendProblem::NotReachedFromRoute { host, port, detail }
            }
        };
        SendError::new(Phase::Tcp, problem)
    }

    /// A connection to the proxy of `opened` itself, to ask it for what goes in the clear.
    pub async fn to_proxy(&self, opened: &Opened) -> Result<TcpStream, SendError> {
        opened.parts.reach_proxy().await
    }

    /// `outgoing` was answered with `status` by `connection`. If it is to a proxy, whether it lets
    /// in who goes by it. A 407 may be of the server that it was asked for, and then it is an
    /// answer as any other; so it is when nobody can say whose it is.
    pub async fn answered(
        &self,
        connection: &Connection,
        outgoing: &Outgoing,
        status: StatusCode,
    ) -> Result<(), SendError> {
        let way = connection.way.as_ref().filter(|_| connection.forwards);
        // Whoever writes who goes by the proxy sees what it says of it.
        let own = outgoing.headers.contains_key(PROXY_AUTHORIZATION);
        let Some(opened) = way.filter(|_| !own) else {
            return Ok(());
        };
        if status != StatusCode::PROXY_AUTHENTICATION_REQUIRED {
            self.let_in(opened).await;
            return Ok(());
        }
        let said = says(&opened.parts, &outgoing.server, true, opened.credential()).await;
        match said {
            Ok(Says::Goes) => {
                self.let_in(opened).await;
                Ok(())
            }
            Ok(Says::Who(ways)) => {
                self.not_let_in(opened);
                Err(opened.refusal_for(ways))
            }
            Ok(Says::Neither) | Err(_) => {
                // It may be wrong, and nobody would be asked for another.
                self.not_let_in(opened);
                Ok(())
            }
        }
    }

    /// The proxy of `opened` took its password: it is kept, if the person wants.
    async fn let_in(&self, opened: &Opened) {
        let password = match &mut *opened.standing() {
            Standing::Good(password) => password.take(),
            Standing::Refused => None,
        };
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
        *opened.standing() = Standing::Refused;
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
    forgotten: Arc<AtomicU64>,
}

impl Routes {
    /// The ones that can still be used. The rest are let go: each closes when nothing goes by it.
    fn alive(&self) -> MutexGuard<'_, Vec<Kept>> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|one| one.since.elapsed() < KEPT && one.opened.is_up());
        kept
    }

    fn take(&self, environment: &Option<String>, route: &Route) -> Option<Opened> {
        let mut kept = self.alive();
        let environment = route.of(environment);
        let is_it =
            |one: &&mut Kept| one.environment.as_ref() == environment && one.route == *route;
        let one = kept.iter_mut().find(is_it)?;
        one.since = Instant::now();
        Some(one.opened.clone())
    }

    /// Lets go of every way through an SSH server, the ones that are being opened too: nothing more
    /// goes by one, nor by a connection that was opened through it. What goes by them now ends as
    /// it would.
    pub fn let_go_of_ssh(&self) {
        self.forgotten.fetch_add(1, Ordering::SeqCst);
        drop(self.alive());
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

    /// The way of `route` to `server`: one that is open, or another. An HTTP proxy of the person's
    /// is told who goes by it only once it has asked for it in the way that is spoken here. Until
    /// then it is asked at each connection, since it may not say the same of every server. What it
    /// takes to open it is noted in `secrets`, the ones of who goes by it.
    pub async fn way_to(
        self: &Arc<Self>,
        environment: &Option<String>,
        route: &Route,
        server: &Server,
        forwards: bool,
        secrets: &SentSecrets,
        lifecycle: &Arc<Lifecycle>,
    ) -> Result<Opened, SendError> {
        let kept = self.take(environment, route);
        if let Some(opened) = &kept {
            secrets.note_way(&opened.told);
        }
        let waits = route.parts.waits_to_be_asked();
        if let Some(opened) = &kept
            && (!waits || opened.credential.is_some())
        {
            return Ok(opened.clone());
        }
        lifecycle.connecting(ConnectPhase::Route);
        if !waits {
            return self
                .open(environment, route, true, secrets, lifecycle)
                .await;
        }
        match says(&route.parts, server, forwards, None).await? {
            Says::Who(ways) if have_basic(&ways) => {
                self.open(environment, route, true, secrets, lifecycle)
                    .await
            }
            Says::Who(ways) => Err(route.parts.asks_otherwise(ways)),
            Says::Goes | Says::Neither => match kept {
                Some(opened) => Ok(opened),
                None => {
                    self.open(environment, route, false, secrets, lifecycle)
                        .await
                }
            },
        }
    }

    /// Opens `route`, asking the person by `lifecycle` what it needs, and keeps it. `tells`: its
    /// proxy is told who goes by it, if it says who.
    async fn open(
        self: &Arc<Self>,
        environment: &Option<String>,
        route: &Route,
        tells: bool,
        secrets: &SentSecrets,
        lifecycle: &Arc<Lifecycle>,
    ) -> Result<Opened, SendError> {
        let parts = &route.parts;
        // Before any key is looked for.
        let forgotten = self.forgotten.load(Ordering::SeqCst);
        let told = SentSecrets::default();
        secrets.note_way(&told);
        let person = Arc::new(Person {
            lifecycle: lifecycle.clone(),
            parts: parts.clone(),
            refused: self.refused.clone(),
            proxy_password: Mutex::default(),
            told: told.clone(),
        });
        let spec = if tells {
            self.refused.left_out(parts, parts.whole_spec().await)
        } else {
            parts.nobodys_spec()
        };
        note(&spec, &told);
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
            credential,
            told,
            standing: Arc::new(Mutex::new(Standing::Good(unchecked))),
            forgotten,
            forgotten_now: self.forgotten.clone(),
        };
        let now = Instant::now();
        {
            let mut kept = self.alive();
            if parts.waits_to_be_asked() && opened.credential.is_some() {
                // It goes in the place of the ones from before it asked.
                kept.retain(|one| one.route != *route || one.opened.credential.is_some());
            }
            kept.push(Kept {
                environment: route.of(environment).cloned(),
                route: route.clone(),
                opened: opened.clone(),
                opened_at: now,
                since: now,
            });
        }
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
    /// What they type to be told to the proxy or to a hop is noted here, before it is.
    told: SentSecrets,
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

/// What a server wrote, without what would hide a part of it nor what it was `told` on the way, and
/// no longer than can be read: the field and the buttons go after it.
fn shown(text: &str, told: &SentSecrets) -> Said {
    let is_shown = |c: &char| *c == '\n' || !is_unseen(*c);
    // Once as it wrote it, since a password may have such a letter, and once as it is seen.
    let once = told.out_of_said(text);
    let seen = once.map(|text| text.chars().filter(is_shown).collect::<String>());
    let Some(text) = seen.and_then(|text| told.out_of_said(&text)) else {
        return Said::Hidden;
    };
    let mut letters = text.chars();
    let mut shown: String = letters.by_ref().take(MOST_TOLD).collect();
    if letters.next().is_some() {
        shown.push('…');
    }
    Said::Text(shown)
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
            SecretRequest::ProxyPassword { user, host } => RouteQuestion::ProxyPassword {
                user,
                // Whole, since nobody wrote it in a profile: they say to whom it is told.
                host: if self.parts.is_persons() {
                    self.parts.proxy()
                } else {
                    host
                },
                can_be_kept: self.parts.proxy_entry.is_some(),
            },
            SecretRequest::Challenge {
                hop,
                host,
                instructions,
                prompt,
                echo,
            } => RouteQuestion::Challenge {
                hop: hop + 1,
                host,
                instructions: shown(&instructions, &self.told),
                prompt: shown(&prompt, &self.told),
                echo,
            },
        };
        let (secret, keep) = self.asked(question).await?;
        match request {
            SecretRequest::ProxyPassword { user, .. } => {
                self.told.note_proxy(user, &secret);
                let typed = self.proxy_password.lock();
                *typed.unwrap_or_else(PoisonError::into_inner) = Some((secret.clone(), keep));
            }
            SecretRequest::Password { .. } => self.told.note_hop(&secret),
            // What is seen as it is typed is no secret.
            SecretRequest::Challenge { echo: true, .. } => {}
            SecretRequest::Challenge { echo: false, .. } => self.told.note_answer(&secret),
            // It opens the key here, and nobody is told it.
            SecretRequest::KeyPassphrase { .. } => {}
        }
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
        self.told.note_hop(&password);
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
        let shown = |text: &str| match shown(text, &SentSecrets::default()) {
            Said::Text(text) => text,
            Said::Hidden => panic!("it was told nothing"),
        };
        assert_eq!(shown("a\u{202e}b\nc"), "ab\nc");
        assert_eq!(shown("a\u{2060}b\u{ad}\u{fe0f}\u{e0041}c"), "abc");
        assert_eq!(shown(&"ñ".repeat(MOST_TOLD)).chars().count(), MOST_TOLD);
        let long = shown(&"ñ".repeat(200_000));
        assert_eq!(long.chars().count(), MOST_TOLD + 1);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn a_text_of_a_server_is_shown_without_what_it_was_told() {
        let told = SentSecrets::default();
        told.note_hop(&Secret::new("hunter2"));
        told.note_hop(&Secret::new("a\u{200d}bcd"));
        told.note_hop(&Secret::new("x\tyz1"));
        told.note_hop(&Secret::new("caf\u{e9}-12"));
        // Also when it is cut in the middle, or written with what is not seen.
        let cut = format!("{}hunter2", "x".repeat(MOST_TOLD - 3));
        for (said, seen) in [
            ("hunter2 has expired", "*** has expired"),
            ("hun\u{200b}ter2 has expired", "*** has expired"),
            ("a\u{200d}bcd has expired", "*** has expired"),
            // As it is seen it is the same one.
            ("abcd has expired", "*** has expired"),
            ("a\u{2060}bcd has expired", "*** has expired"),
            ("hun\u{ad}ter\u{fe0f}2 has expired", "*** has expired"),
            ("hun\tter2 has expired", "*** has expired"),
            ("x\tyz1 has expired", "*** has expired"),
            ("cafe\u{301}-12 has expired", "*** has expired"),
            (&cut, &format!("{}***", "x".repeat(MOST_TOLD - 3))),
            (
                "The code of your app, 6 digits: ",
                "The code of your app, 6 digits: ",
            ),
            ("New password: ", "New password: "),
        ] {
            assert_eq!(shown(said, &told), Said::Text(seen.into()), "{said:?}");
        }
        // Where one so short was would say it.
        told.note_hop(&Secret::new("abc"));
        for said in ["abc has expired", "a\u{200b}bc", "a\tbc"] {
            assert_eq!(shown(said, &told), Said::Hidden, "{said:?}");
        }
        let asks = "New password: ";
        assert_eq!(shown(asks, &told), Said::Text(asks.into()));
    }
}
