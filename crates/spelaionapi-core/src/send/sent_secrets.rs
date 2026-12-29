//! The secrets of a send that are known only once it is on its way: the cookies that go with it, and
//! the password of the proxy that it goes by. What comes back may have them. Whoever keeps or
//! shows any of it takes them out first, and asks for them then: more may have gone since
//! (`add_to`). Kept apart so that a change here needs a person (`.github/CODEOWNERS`).

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use spelaion_files::Secret;

use super::route::Credential;
use crate::known_secrets::KnownSecrets;

/// Its clones are of the same send.
#[derive(Clone, Default)]
pub(crate) struct SentSecrets(Arc<Mutex<Vec<Sent>>>);

/// It has no `Debug`.
enum Sent {
    /// As their `Cookie` header had them.
    Cookies(String),
    /// What a proxy was told of who goes by it, or would be if it asked.
    Proxy { user: String, password: Secret },
}

impl fmt::Debug for SentSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SentSecrets").finish_non_exhaustive()
    }
}

impl SentSecrets {
    fn all(&self) -> MutexGuard<'_, Vec<Sent>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn note_cookies(&self, cookies: &str) {
        self.all().push(Sent::Cookies(cookies.to_owned()));
    }

    pub(super) fn note_proxy(&self, credential: &Credential) {
        self.all().push(Sent::Proxy {
            user: credential.user.clone(),
            password: credential.password.clone(),
        });
    }

    /// Adds the ones that have gone until now to what is `known`.
    pub fn add_to(&self, known: &mut KnownSecrets) {
        for sent in self.all().iter() {
            match sent {
                Sent::Cookies(cookies) => known.add_written("", cookies),
                Sent::Proxy { user, password } => known.add_basic(user, password.expose()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever hides them has a clone since before anything went.
    #[test]
    fn all_that_has_gone_is_known_whatever_it_is() {
        let sent = SentSecrets::default();
        let hides = sent.clone();
        let out_of = |text: &str| {
            let mut known = KnownSecrets::default();
            hides.add_to(&mut known);
            known.out_of(text)
        };
        // `me:proxied-by-me`, as a proxy is told it.
        let said = "c00kie-of-mine, proxied-by-me, bWU6cHJveGllZC1ieS1tZQ==";
        assert_eq!(out_of(said), said);
        sent.note_cookies("sid=c00kie-of-mine");
        let without_cookie = "***, proxied-by-me, bWU6cHJveGllZC1ieS1tZQ==";
        assert_eq!(out_of(said), without_cookie);
        sent.note_proxy(&Credential {
            user: "me".into(),
            password: Secret::new("proxied-by-me"),
        });
        assert_eq!(out_of(said), "***, ***, ***");
    }
}
