//! The way to a server through the proxy and the SSH hops of a network profile (ADR-003), opened
//! by `spelaion-transport`. It is kept open between sends, as connections are, so that nobody is
//! asked for the same password at each one: only for the same environment and the same profile.
//!
//! A password is kept in the keychain only once it let somebody in, and one from there that did not
//! is asked for the next time.
//!
//! The keys of the hops are checked there. A changed one is an error that nothing here answers.

use std::fmt;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use async_trait::async_trait;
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

use super::error::{SendError, SendProblem};
use super::lifecycle::{Lifecycle, Phase};
use super::outgoing::Server;
use super::route_error::{RouteError, RouteStep};
use super::route_questions::{RouteAnswer, RouteQuestion};

/// How long one waits for another send.
const KEPT: Duration = Duration::from_secs(5 * 60);

/// The most characters that are shown of a text that a server wrote.
const MOST_TOLD: usize = 500;

/// A network profile ready to be gone through, with the secrets that could be read. Two are equal
/// when they are the same way, whatever their secrets are worth: one that is open goes on.
#[derive(Clone)]
pub struct Route {
    parts: Arc<RouteParts>,
}

pub(crate) struct RouteParts {
    /// The profile's file, or what tells it from any other.
    pub id: String,
    /// With nothing left to replace.
    pub says: ProfileFile,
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

impl RouteParts {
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

    /// What `parts` says, without them.
    fn left_out(&self, parts: &RouteParts) -> RouteSpec {
        let mut spec = parts.spec.clone();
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
    /// The proxy's password that the person wants kept, while nothing has gone by it.
    unchecked: Arc<Mutex<Option<Secret>>>,
}

impl Opened {
    fn is_up(&self) -> bool {
        *self.way.state().borrow() == ConnectionState::Up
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
            self.refused.note(error, &opened.parts, &opened.spec);
            // The next send opens another, and asks.
            self.alive()
                .retain(|one| !Arc::ptr_eq(&one.opened.way, &opened.way));
        }
        let stream = stream.map_err(|error| {
            let detail = match error {
                TransportError::Target { message, .. } => message,
                error => error.to_string(),
            };
            let problem = SendProblem::NotReachedFromRoute {
                host: server.name(),
                port: server.port,
                detail,
            };
            SendError::new(Phase::Tcp, problem)
        })?;
        let unchecked = opened.unchecked.lock();
        let password = unchecked.unwrap_or_else(PoisonError::into_inner).take();
        if let Some(password) = password {
            let entry = opened.parts.proxy_entry.clone();
            self.refused.accepted(entry.as_ref());
            opened.parts.remember(entry, &password).await;
        }
        Ok(Carried {
            stream,
            _way: opened.way.clone(),
        })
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
        let is_it = |one: &&mut Kept| one.environment == *environment && one.route == *route;
        let one = kept.iter_mut().find(is_it)?;
        one.since = Instant::now();
        Some(one.opened.clone())
    }

    /// Lets go of the way of `route` that was already open at `started`: a server was asked for by
    /// it, and no answer came. One that goes by its proxy alone has nothing open to be lost.
    pub fn silent(&self, environment: &Option<String>, route: &Route, started: Instant) {
        self.alive().retain(|one| {
            one.environment != *environment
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
        let spec = self.refused.left_out(parts);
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
            let error = RouteError::of(error, step(&spec, at));
            SendError::new(Phase::Route, SendProblem::Route(error))
        })?;
        let mut unchecked = person.proxy_password();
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
            unchecked: Arc::new(Mutex::new(unchecked)),
        };
        let now = Instant::now();
        self.alive().push(Kept {
            environment: environment.clone(),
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
    /// One that they want kept, once the proxy takes it.
    proxy_password: Mutex<Option<Secret>>,
}

impl Person {
    async fn asked(&self, question: RouteQuestion) -> Option<(Secret, bool)> {
        match self.lifecycle.ask(question).await {
            RouteAnswer::Text { secret, keep } => Some((secret, keep)),
            RouteAnswer::Yes | RouteAnswer::No => None,
        }
    }

    fn proxy_password(&self) -> Option<Secret> {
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
                    host,
                    can_be_kept: self.parts.proxy_entry.is_some(),
                };
                let (secret, keep) = self.asked(question).await?;
                if keep {
                    let kept = self.proxy_password.lock();
                    *kept.unwrap_or_else(PoisonError::into_inner) = Some(secret.clone());
                }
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
            .with_keychain(move |keychain| keychain::forget(keychain, &entry, None).ok())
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
