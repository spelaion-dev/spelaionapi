//! The secrets of a send that nobody knows before it goes: the cookies that go with it, and the
//! password of the proxy that it goes by. What comes back may have them, and they are taken out of
//! it before it is kept (`known_secrets`).

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::route::Credential;
use crate::known_secrets::KnownSecrets;

/// Its clones are of the same send.
#[derive(Clone, Default)]
pub(crate) struct SentSecrets(Arc<Mutex<Noted>>);

#[derive(Default)]
struct Noted {
    /// Each as its `Cookie` header had them.
    cookies: Vec<String>,
    /// Of users and passwords.
    proxies: KnownSecrets,
}

impl fmt::Debug for SentSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SentSecrets").finish_non_exhaustive()
    }
}

impl SentSecrets {
    fn noted(&self) -> MutexGuard<'_, Noted> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn note_cookies(&self, cookies: &str) {
        self.noted().cookies.push(cookies.to_owned());
    }

    pub(super) fn note_proxy(&self, credential: &Credential) {
        let password = credential.password.expose();
        self.noted().proxies.add_basic(&credential.user, password);
    }

    /// Adds the ones that have gone until now.
    pub fn add_to(&self, known: &mut KnownSecrets) {
        let noted = self.noted();
        for cookies in &noted.cookies {
            known.add_written("", cookies);
        }
        known.add_all(&noted.proxies);
    }
}
