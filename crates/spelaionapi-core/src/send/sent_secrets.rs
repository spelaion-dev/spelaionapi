//! What went with a send and is known only once it is on its way: its cookies, and what a token
//! was asked for with. It is taken out of what came back before that is kept, and looked for in
//! an address that an answer points to. Kept apart so that a change here needs a person
//! (`.github/CODEOWNERS`).

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use crate::known_secrets::KnownSecrets;

/// Its clones are of the same send.
#[derive(Clone, Default)]
pub(crate) struct SentSecrets(Arc<Mutex<Vec<Sent>>>);

#[derive(Clone)]
enum Sent {
    /// As their `Cookie` header had them.
    Cookies(String),
    /// A token, a code or what proves whose it is.
    Whole(String),
}

impl fmt::Debug for SentSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SentSecrets").finish_non_exhaustive()
    }
}

impl SentSecrets {
    pub(super) fn note_cookies(&self, cookies: &str) {
        self.note(Sent::Cookies(cookies.to_owned()));
    }

    pub(super) fn note_whole(&self, secret: &str) {
        self.note(Sent::Whole(secret.to_owned()));
    }

    fn note(&self, sent: Sent) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.push(sent);
    }

    /// Adds them to what is `known`.
    pub fn add_to(&self, known: &mut KnownSecrets) {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for sent in all.iter() {
            match sent {
                Sent::Cookies(cookies) => known.add_written("", cookies),
                Sent::Whole(secret) => known.add("", secret),
            }
        }
    }
}
