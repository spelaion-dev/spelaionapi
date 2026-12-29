//! The connections kept open after a send, for the next one to the same server (ADR-003).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::connect::{Connection, Sender};
use super::outgoing::Server;
use super::route::Route;
use super::tls::TlsSettings;

/// How long one waits for another send. Longer, and what is between here and the server may
/// have forgotten it without saying so.
const KEPT: Duration = Duration::from_secs(60);

/// How long a connection has to be ready again once its answer has ended.
const TIDY: Duration = Duration::from_millis(50);

/// What two sends must have in common to go by the same connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Key {
    pub environment: Option<String>,
    /// The way there; `None`, directly.
    pub route: Option<Route>,
    pub server: Server,
    pub tls: TlsSettings,
}

struct Kept {
    key: Key,
    connection: Connection,
    since: Instant,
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
        kept.retain(|one| one.since.elapsed() < KEPT && one.connection.is_good());
        kept
    }

    /// One for `key`. By HTTP/1.1 nobody else has it until it is kept again; by HTTP/2 several
    /// sends share it.
    pub fn take(&self, key: &Key) -> Option<Connection> {
        let mut kept = self.alive();
        let at = kept.iter().rposition(|one| one.key == *key)?;
        let one = &mut kept[at];
        if let Sender::Http2(sender, pulse) = &one.connection.sender {
            one.since = Instant::now();
            return Some(Connection {
                sender: Sender::Http2(sender.clone(), pulse.clone()),
                refusal: one.connection.refusal.clone(),
                reached: one.connection.reached.clone(),
                tap: one.connection.tap.clone(),
            });
        }
        Some(kept.swap_remove(at).connection)
    }

    /// Keeps `connection`, whose answer has ended, if it can take another request.
    pub async fn keep(self: &Arc<Self>, key: Key, mut connection: Connection) {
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
            });
        }
        // So that the last one is closed too, with no other send to do it.
        let idle = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep(KEPT + TIDY).await;
            if let Some(idle) = idle.upgrade() {
                drop(idle.alive());
            }
        });
    }
}
