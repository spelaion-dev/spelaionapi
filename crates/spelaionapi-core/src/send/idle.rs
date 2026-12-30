//! The connections kept open after a send, for the next one to the same server (ADR-003).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use hyper::HeaderMap;
use hyper::header::HeaderName;

use super::Terms;
use super::connect::{Connection, Sender};
use super::outgoing::{Outgoing, Server};
use super::route::Route;
use super::sent_secrets::SentSecrets;
use super::tls::TlsSettings;
use crate::collections::OnlyHttp;

/// How long one waits for another send. Longer, and what is between here and the server may
/// have forgotten it without saying so.
const KEPT: Duration = Duration::from_secs(60);

/// How much sooner than a server says it is let go: the server starts to count before its answer
/// is here, and a request takes time to arrive.
const SPARE: Duration = Duration::from_secs(1);

/// `timeout=5`: in how many seconds the server closes a connection that nobody uses.
const KEEP_ALIVE: HeaderName = HeaderName::from_static("keep-alive");

/// How long a connection has to be ready again once its answer has ended.
const TIDY: Duration = Duration::from_millis(50);

/// How long the connection of an answer with these `headers` waits for another send. A request
/// that goes as the server closes it is lost, and is never sent again.
pub(super) fn time_kept(headers: &HeaderMap) -> Duration {
    let values = headers.get_all(KEEP_ALIVE).iter();
    let said = values
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|one| one.split_once('='))
        .filter(|(name, _)| name.trim().eq_ignore_ascii_case("timeout"))
        .filter_map(|(_, seconds)| seconds.trim().trim_matches('"').parse().ok())
        .map(Duration::from_secs)
        .min();
    said.map_or(KEPT, |said| KEPT.min(said.saturating_sub(SPARE)))
}

/// What two sends must have in common to go by the same connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Key {
    pub environment: Option<String>,
    /// The way there; `None`, directly.
    pub route: Option<Route>,
    /// Whether it is to the proxy of `route`, and what goes by it is asked of it.
    pub forwards: bool,
    pub server: Server,
    pub tls: TlsSettings,
    /// The only version that is spoken by it.
    pub http: Option<OnlyHttp>,
}

impl Key {
    /// Of what `outgoing` goes by when its way is `route`.
    pub fn of(outgoing: &Outgoing, terms: &Terms, route: Option<Route>) -> Self {
        // What a proxy forwards on its own is HTTP/1.1: another version goes through it.
        let forwards = match terms.http {
            Some(OnlyHttp::Http2) => false,
            Some(OnlyHttp::Http1_1) | None => {
                route.as_ref().is_some_and(|route| route.forwards(outgoing))
            }
        };
        Self {
            environment: terms.environment.clone(),
            forwards,
            route,
            server: outgoing.server.clone(),
            tls: terms.tls.clone(),
            http: terms.http,
        }
    }
}

struct Kept {
    key: Key,
    connection: Connection,
    since: Instant,
    /// As `time_kept` says.
    time: Duration,
}

#[derive(Default)]
pub(super) struct Idle {
    kept: Mutex<Vec<Kept>>,
}

impl Idle {
    /// The ones that can still be used: the rest are let go, and each closes when the sends that
    /// still go by it end.
    fn alive(&self) -> MutexGuard<'_, Vec<Kept>> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|one| one.since.elapsed() < one.time && one.connection.is_good());
        kept
    }

    /// One for `key`. By HTTP/1.1 nobody else has it until it is kept again; by HTTP/2 several
    /// sends share it. What its way was told is noted in `secrets`, the ones of who takes it.
    pub fn take(&self, key: &Key, secrets: &SentSecrets) -> Option<Connection> {
        let taken = self.taken(key)?;
        if let Some(way) = &taken.way {
            secrets.note_way(&way.told);
        }
        Some(taken)
    }

    fn taken(&self, key: &Key) -> Option<Connection> {
        let mut kept = self.alive();
        let at = kept.iter().rposition(|one| one.key == *key)?;
        let one = &mut kept[at];
        if let Sender::Http2(sender, pulse) = &one.connection.sender {
            one.since = Instant::now();
            return Some(Connection {
                sender: Sender::Http2(sender.clone(), pulse.clone()),
                refusal: one.connection.refusal.clone(),
                way: one.connection.way.clone(),
                forwards: one.connection.forwards,
            });
        }
        Some(kept.swap_remove(at).connection)
    }

    /// Keeps `connection`, whose answer has ended, for `time` if it can take another request.
    pub async fn keep(self: &Arc<Self>, key: Key, mut connection: Connection, time: Duration) {
        if time.is_zero() {
            return;
        }
        // Not for long: a server that answered before the whole request arrived may never read
        // the rest of it.
        if !matches!(
            tokio::time::timeout(TIDY, connection.ready()).await,
            Ok(true)
        ) {
            return;
        }
        {
            let mut kept = self.alive();
            let shared = matches!(connection.sender, Sender::Http2(..));
            if shared && kept.iter().any(|one| one.key == key) {
                return;
            }
            kept.push(Kept {
                key,
                connection,
                since: Instant::now(),
                time,
            });
        }
        // So that the last one is closed too, with no other send to do it.
        let idle = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep(time + TIDY).await;
            if let Some(idle) = idle.upgrade() {
                drop(idle.alive());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_waits_for_less_than_its_server_says() {
        for (said, seconds) in [
            (&[][..], 60),
            (&["timeout=5"], 4),
            (&["max=100, Timeout = \"30\""], 29),
            (&["max=100", "timeout=9, timeout=7"], 6),
            (&["timeout=3600"], 60),
            (&["timeout=1"], 0),
            (&["timeout=0"], 0),
            (&["timeout=soon, max", "", "timeout"], 60),
        ] {
            let mut headers = HeaderMap::new();
            for value in said {
                headers.append(KEEP_ALIVE, value.parse().unwrap());
            }
            assert_eq!(
                time_kept(&headers),
                Duration::from_secs(seconds),
                "{said:?}"
            );
        }
    }
}
